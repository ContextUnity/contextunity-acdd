//! Spec collection, item schema, and roadmap display configuration.

use super::constants::DEFAULT_SPEC_DIGITS;
use crate::contracts::schema::SchemaDef;
use crate::errors::{AcddError, ErrorCode};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

fn default_spec_digits() -> usize {
    DEFAULT_SPEC_DIGITS
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawSpecFields {
    Schema(Box<SchemaDef>),
    Properties(BTreeMap<String, SchemaDef>),
}

pub(super) fn deserialize_optional_spec_fields<'de, D>(
    deserializer: D,
) -> std::result::Result<Option<SchemaDef>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = Option::<RawSpecFields>::deserialize(deserializer)?;
    Ok(raw.map(|r| match r {
        RawSpecFields::Schema(schema) => *schema,
        RawSpecFields::Properties(properties) => SchemaDef {
            properties,
            ..SchemaDef::object()
        },
    }))
}

/// ANSI color mode for CLI roadmap rendering (`acdd.yaml` `roadmap.color`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RoadmapColorMode {
    /// Enable ANSI colors when stdout is a TTY and `NO_COLOR` is unset.
    #[default]
    Auto,
    /// Always emit ANSI colors (unless overridden by `NO_COLOR` or CLI `--color`).
    Always,
    /// Never emit ANSI escape sequences.
    Never,
}

/// Typed badge selector key projected onto roadmap entries (`roadmap.badges`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RoadmapBadgeKey {
    /// Derived readiness label (`ready`, `blocked`, `in_progress`, `archived`).
    Readiness,
    /// Spec collection name.
    Spec,
    /// Entry lifecycle status.
    Status,
    /// Spec document type (`contract`, `plan`, etc.).
    DocType,
    /// Bound workflow name.
    Workflow,
    /// Spec ID.
    Id,
    /// Joined spec tags.
    Tags,
    /// Custom frontmatter/schema field name.
    Field(String),
}

/// Typed grouping axis for roadmap rendering (`roadmap.group_by` and `--group-by`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RoadmapGroupBy {
    /// Topological dependency wave ordering (default).
    Wave,
    /// Group by spec collection name.
    Spec,
    /// Group by entry status.
    Status,
    /// Group by document type.
    DocType,
    /// Group by derived readiness label.
    Readiness,
    /// Group by custom schema field or projected badge name.
    Field(String),
}

macro_rules! impl_roadmap_key {
    ($ty:ident, $label:expr, { $($lit:literal => $variant:ident),+ $(,)? }) => {
        impl $ty {
            /// Returns the canonical string form of this key.
            pub fn as_str(&self) -> &str {
                match self {
                    $(Self::$variant => $lit,)+
                    Self::Field(name) => name.as_str(),
                }
            }
        }

        impl std::str::FromStr for $ty {
            type Err = AcddError;

            fn from_str(raw: &str) -> std::result::Result<Self, Self::Err> {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!("{} must not be empty", $label),
                    ));
                }
                Ok(match trimmed {
                    $($lit => Self::$variant,)+
                    other => Self::Field(other.to_owned()),
                })
            }
        }

        impl std::fmt::Display for $ty {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl Serialize for $ty {
            fn serialize<S: serde::Serializer>(
                &self,
                serializer: S,
            ) -> std::result::Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> Deserialize<'de> for $ty {
            fn deserialize<D: serde::Deserializer<'de>>(
                deserializer: D,
            ) -> std::result::Result<Self, D::Error> {
                let raw = String::deserialize(deserializer)?;
                raw.parse().map_err(serde::de::Error::custom)
            }
        }

        impl schemars::JsonSchema for $ty {
            fn schema_name() -> std::borrow::Cow<'static, str> {
                std::borrow::Cow::Borrowed(stringify!($ty))
            }

            fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
                String::json_schema(generator)
            }
        }
    };
}

impl_roadmap_key!(RoadmapBadgeKey, "roadmap.badges entry", {
    "readiness" => Readiness,
    "spec" => Spec,
    "status" => Status,
    "doc_type" => DocType,
    "workflow" => Workflow,
    "id" => Id,
    "tags" => Tags,
});

impl_roadmap_key!(RoadmapGroupBy, "roadmap.group_by axis", {
    "wave" => Wave,
    "spec" => Spec,
    "status" => Status,
    "doc_type" => DocType,
    "readiness" => Readiness,
});

/// Workspace CLI roadmap display configuration (`roadmap:` in `acdd.yaml`).
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RoadmapDisplayConfig {
    /// Ordered field/readiness badge keys projected on roadmap entries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub badges: Vec<RoadmapBadgeKey>,
    /// Default grouping axis (`wave`, `spec`, or custom schema field name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_by: Option<RoadmapGroupBy>,
    /// Default ANSI color policy (`auto | always | never`).
    #[serde(default)]
    pub color: RoadmapColorMode,
}

impl RoadmapDisplayConfig {
    /// Validate roadmap display settings.
    pub fn validate(&self) -> std::result::Result<(), AcddError> {
        for badge in &self.badges {
            ensure_not_blank(badge.as_str(), "roadmap.badges entries must not be empty")?;
        }
        if let Some(group_by) = &self.group_by {
            ensure_not_blank(
                group_by.as_str(),
                "roadmap.group_by must not be empty when specified",
            )?;
        }
        Ok(())
    }
}

/// Named item collection declaration under `specs.<name>.items.<collection>`.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SpecItemConfig {
    /// Singular Markdown heading token (`### <item>: <ref>`), defaulting to the collection key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// Optional `SchemaDef` (or property map) validating item-specific fields.
    #[serde(
        default,
        deserialize_with = "deserialize_optional_spec_fields",
        skip_serializing_if = "Option::is_none"
    )]
    pub fields: Option<SchemaDef>,
    /// Optional item field names containing citations verified by `ClaimGrounder`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub citation_fields: Vec<String>,
}

impl SpecItemConfig {
    /// Effective singular heading token (`### <item>: <ref>`).
    pub fn effective_item_token<'a>(&'a self, collection_key: &'a str) -> &'a str {
        self.item.as_deref().unwrap_or(collection_key)
    }

    /// Keeps the local item token (and merges fields via `merge`), filling gaps from an external declaration.
    pub fn absorb_external(
        &mut self,
        ext: SpecItemConfig,
        merge: impl FnOnce(
            Option<SchemaDef>,
            Option<SchemaDef>,
        ) -> std::result::Result<Option<SchemaDef>, AcddError>,
    ) -> std::result::Result<(), AcddError> {
        self.item = self.item.take().or(ext.item);
        self.fields = merge(ext.fields, self.fields.take())?;
        if self.citation_fields.is_empty() {
            self.citation_fields = ext.citation_fields;
        }
        Ok(())
    }
}

/// Configuration for a spec collection under `specs:` in `acdd.yaml`.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SpecConfig {
    /// Legacy single workspace-relative directory path containing spec documents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Multi-entry workspace-relative paths or glob patterns (e.g. `extensions/*/docs/milestones`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// Optional built-in Spec base (`contract` or `memory`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// Optional external spec schema reference (`<name> | <path>[:<sha256_prefix>]`) resolved in `specs_dirs`.
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub spec_ref: Option<String>,
    /// Optional explicit workflow for specs in this collection (else workspace default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
    /// Whether specs in this collection appear in `acdd roadmap` by default (`true` on `contract`, `false` on `memory`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roadmap: Option<bool>,
    /// Optional single-segment entry ignore patterns under this collection (defaults to `["archive", ".*", "README.md", "AGENTS.md", "CLAUDE.md"]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ignore: Option<Vec<String>>,
    /// Allowed spec ID prefixes (e.g. `["AC"]`).
    #[serde(default)]
    pub prefixes: Vec<String>,
    /// Zero-padded numeric suffix width for drafted spec IDs.
    #[serde(default = "default_spec_digits")]
    pub digits: usize,
    /// Optional `SchemaDef` (or property map) validating extra Spec frontmatter fields.
    #[serde(
        default,
        deserialize_with = "deserialize_optional_spec_fields",
        skip_serializing_if = "Option::is_none"
    )]
    pub fields: Option<SchemaDef>,
    /// Optional named item collections (`spec.<collection>` -> `### <item>: <ref>`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub items: BTreeMap<String, SpecItemConfig>,
}

impl Default for SpecConfig {
    fn default() -> Self {
        Self {
            path: None,
            paths: Vec::new(),
            base: None,
            spec_ref: None,
            workflow: None,
            roadmap: None,
            ignore: None,
            prefixes: Vec::new(),
            digits: DEFAULT_SPEC_DIGITS,
            fields: None,
            items: BTreeMap::new(),
        }
    }
}

/// Default single-segment directory and router-doc ignore patterns for spec collections when `ignore:` is omitted.
pub(crate) const DEFAULT_SPEC_IGNORE: &[&str] =
    &["archive", ".*", "README.md", "AGENTS.md", "CLAUDE.md"];

impl SpecConfig {
    /// Effective built-in base (`"contract"` or `"memory"`) for a named collection,
    /// returning `None` when `ref:` binds an external `.acdd/specs/*.yaml` schema directly.
    pub fn effective_builtin_base(&self, collection_key: Option<&str>) -> Option<&str> {
        if let Some(ref base) = self.base {
            return Some(base.as_str());
        }
        if self.spec_ref.is_some() {
            return None;
        }
        if collection_key == Some("memory") {
            return Some("memory");
        }
        Some("contract")
    }

    /// Effective default roadmap visibility taking collection key (`"memory"` shorthand) into account.
    pub fn effective_roadmap(&self, collection_key: Option<&str>) -> bool {
        self.roadmap
            .unwrap_or_else(|| self.effective_builtin_base(collection_key) != Some("memory"))
    }

    /// Effective single-segment ignore patterns (`DEFAULT_SPEC_IGNORE` when `ignore:` is omitted).
    pub fn effective_ignore_patterns(&self) -> Vec<&str> {
        match &self.ignore {
            Some(entries) => entries.iter().map(String::as_str).collect(),
            None => DEFAULT_SPEC_IGNORE.to_vec(),
        }
    }

    /// Return `true` if a single directory or file entry `name` matches this collection's `ignore` patterns.
    pub fn is_ignored_entry_name(&self, name: &str) -> bool {
        if name.is_empty() || name.contains('/') || name.contains('\\') {
            return false;
        }
        self.effective_ignore_patterns()
            .into_iter()
            .any(|pat| crate::path_policy::glob_matches(pat, name))
    }

    /// Return `true` if a single directory segment `name` matches this collection's `ignore` patterns.
    pub fn is_ignored_dir_name(&self, name: &str) -> bool {
        self.is_ignored_entry_name(name)
    }

    /// Return `true` if `rel` lies inside an ignored subdirectory or matches an ignored entry name
    /// strictly below this collection's matched concrete root (e.g. `archive/`, `.retro/`, `README.md`).
    pub fn is_ignored_rel_path(&self, rel: &str) -> bool {
        let trimmed = rel.trim().replace('\\', "/");
        let norm = trimmed
            .strip_prefix("./")
            .unwrap_or(&trimmed)
            .trim_end_matches('/');
        if norm.is_empty() {
            return false;
        }
        let Some(root) = self.matched_concrete_root(norm) else {
            return false;
        };
        let Some(rest) = norm.strip_prefix(&root).and_then(|s| s.strip_prefix('/')) else {
            return false;
        };
        rest.split('/').any(|seg| self.is_ignored_entry_name(seg))
    }

    /// Return `true` if every path matched by `other_pat` lies strictly inside an ignored
    /// subdirectory of `self` (so the two collections' active file sets are disjoint).
    pub fn ignores_subpattern(&self, other_pat: &str) -> bool {
        let variants = crate::path_policy::expand_glob_braces(other_pat);
        !variants.is_empty()
            && variants.into_iter().all(|variant| {
                let Some(normalized) = crate::path_policy::normalize_rel_path(&variant) else {
                    return false;
                };
                let base = normalized.strip_suffix("/**").unwrap_or(&normalized);
                let Some(root) = self.matched_concrete_root(&format!("{base}/__probe__")) else {
                    return false;
                };
                let Some(dir_rest) = base.strip_prefix(&root).and_then(|s| s.strip_prefix('/'))
                else {
                    return false;
                };
                dir_rest.split('/').any(|seg| self.is_ignored_dir_name(seg))
            })
    }

    /// Return all configured normalized patterns (`path` followed by `paths`, deduplicated in order).
    pub fn patterns(&self) -> Vec<&str> {
        let mut out = Vec::new();
        if let Some(ref p) = self.path {
            if !p.is_empty() {
                out.push(p.as_str());
            }
        }
        for p in &self.paths {
            if !p.is_empty() && !out.contains(&p.as_str()) {
                out.push(p.as_str());
            }
        }
        out
    }

    /// Return the first literal non-glob pattern suitable as a target directory for `acdd draft`.
    pub fn default_draft_dir(&self) -> Option<&str> {
        self.patterns().into_iter().find(|pat| {
            !pat.contains('*') && !pat.contains('?') && !pat.contains('{') && !pat.contains('[')
        })
    }

    /// Return the length of the longest configured pattern matching `rel` (a workspace-relative
    /// file or directory path), or `None` if no pattern matches.
    pub fn longest_matching_pattern_len(&self, rel: &str) -> Option<usize> {
        let trimmed = rel.trim().replace('\\', "/");
        let norm = trimmed
            .strip_prefix("./")
            .unwrap_or(&trimmed)
            .trim_end_matches('/');
        if norm.is_empty() {
            return None;
        }
        self.patterns()
            .into_iter()
            .filter(|pat| {
                crate::path_policy::glob_matches(pat, norm)
                    || crate::path_policy::glob_matches(&format!("{pat}/**"), norm)
            })
            .map(str::len)
            .max()
    }

    /// Return `true` if `rel` (a workspace-relative file or directory path) falls under any pattern.
    pub fn matches_rel_path(&self, rel: &str) -> bool {
        self.longest_matching_pattern_len(rel).is_some()
    }

    /// Resolve the owning concrete collection root directory for a matched workspace-relative spec path.
    ///
    /// For example, `docs/milestones/team/target.md` under `docs/milestones` (or `docs/milestones/**`)
    /// resolves to `docs/milestones`, and `extensions/pkg/docs/milestones/team/target.md` under
    /// `extensions/*/docs/milestones` resolves to `extensions/pkg/docs/milestones`.
    pub fn matched_concrete_root(&self, rel: &str) -> Option<String> {
        let trimmed = rel.trim().replace('\\', "/");
        let norm = trimmed
            .strip_prefix("./")
            .unwrap_or(&trimmed)
            .trim_end_matches('/');
        if norm.is_empty() {
            return None;
        }
        let rel_segs: Vec<&str> = norm.split('/').collect();
        let max_dir_segs = rel_segs.len().saturating_sub(1).max(1);
        let mut best: Option<String> = None;
        for pat in self.patterns() {
            for variant in crate::path_policy::expand_glob_braces(pat) {
                let mut dir_segs: Vec<&str> = variant.split('/').collect();
                while dir_segs.last() == Some(&"**") && dir_segs.len() > 1 {
                    dir_segs.pop();
                }
                let dir_pattern = dir_segs.join("/");
                if let Some(k) = (1..=max_dir_segs).find(|&k| {
                    let prefix = rel_segs[..k].join("/");
                    !crate::file_roles::has_archive_segment(&prefix)
                        && crate::path_policy::glob_matches(&dir_pattern, &prefix)
                }) {
                    let root = rel_segs[..k].join("/");
                    if best.as_ref().is_none_or(|cur| root.len() > cur.len()) {
                        best = Some(root);
                    }
                }
            }
        }
        best
    }

    /// Return `true` if `rel_posix` is a direct `.md` child of `<concrete_root>/archive/`
    /// owned by this collection.
    pub fn is_direct_archive_file(&self, rel_posix: &str) -> bool {
        let norm = rel_posix.strip_prefix("./").unwrap_or(rel_posix);
        if norm.contains('\\') || !norm.ends_with(".md") {
            return false;
        }
        let Some((archive_dir, file_name)) = norm.rsplit_once('/') else {
            return false;
        };
        if file_name.is_empty()
            || file_name == "."
            || file_name == ".."
            || archive_dir
                .split('/')
                .any(|seg| seg.is_empty() || seg == "." || seg == "..")
        {
            return false;
        }
        let Some((root_rel, archive_leaf)) = archive_dir.rsplit_once('/') else {
            return false;
        };
        if !crate::file_roles::has_archive_segment(archive_leaf) || root_rel.is_empty() {
            return false;
        }
        self.matched_concrete_root(norm).as_deref() == Some(root_rel)
    }
}

/// Returns the default `specs:` collections (`milestones` and `plans`).
pub fn default_specs() -> BTreeMap<String, SpecConfig> {
    BTreeMap::from([
        (
            "milestones".to_owned(),
            SpecConfig {
                path: Some("docs/milestones".to_owned()),
                prefixes: vec!["AC".to_owned()],
                ..SpecConfig::default()
            },
        ),
        (
            "plans".to_owned(),
            SpecConfig {
                path: Some("docs/plans".to_owned()),
                ..SpecConfig::default()
            },
        ),
    ])
}

fn validate_spec_fields_schema(
    schema: &SchemaDef,
    ctx: &str,
) -> std::result::Result<(), AcddError> {
    if schema.schema_type != "object" {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!(
                "{ctx} schema must have type 'object', got '{}'",
                schema.schema_type
            ),
        ));
    }
    schema
        .validate_schema(ctx)
        .map_err(|err| AcddError::new(ErrorCode::SpecSchemaInvalid, err.message))
}

pub(super) fn normalize_spec_collection_path(raw: &str) -> std::result::Result<String, AcddError> {
    crate::path_policy::normalize_rel_path(raw)
        .filter(|normalized| crate::path_policy::is_valid_scope_glob(normalized))
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!(
                    "spec collection path '{raw}' must be a normalized workspace-relative path or glob"
                ),
            )
        })
}

fn spec_schema_error(message: impl Into<String>) -> AcddError {
    AcddError::new(ErrorCode::SpecSchemaInvalid, message)
}

pub(super) fn validate_and_normalize_specs(
    specs: &mut BTreeMap<String, SpecConfig>,
) -> std::result::Result<(), AcddError> {
    let mut normalized_entries: Vec<(String, Vec<String>)> = Vec::with_capacity(specs.len());
    for (name, cfg) in specs.iter_mut() {
        normalized_entries.push((name.clone(), validate_and_normalize_spec(name, cfg)?));
    }
    for (i, (left_name, left_pats)) in normalized_entries.iter().enumerate() {
        let left_cfg = &specs[left_name];
        for (right_name, right_pats) in normalized_entries.iter().skip(i + 1) {
            let right_cfg = &specs[right_name];
            let overlap = left_pats
                .iter()
                .flat_map(|a| right_pats.iter().map(move |b| (a, b)))
                .find(|(a, b)| {
                    crate::path_policy::patterns_overlap(a, b)
                        && !left_cfg.ignores_subpattern(b)
                        && !right_cfg.ignores_subpattern(a)
                });
            if let Some((pat_a, pat_b)) = overlap {
                return Err(spec_schema_error(format!(
                    "specs.{left_name} pattern '{pat_a}' overlaps specs.{right_name} pattern '{pat_b}'"
                )));
            }
        }
    }
    Ok(())
}

fn validate_spec_items_config(
    name: &str,
    items: &BTreeMap<String, SpecItemConfig>,
) -> std::result::Result<(), AcddError> {
    let mut seen_item_tokens = BTreeSet::new();
    for (col_key, item_cfg) in items {
        if col_key.trim().is_empty() {
            return Err(spec_schema_error(format!(
                "specs.{name}.items collection key must not be empty"
            )));
        }
        if let Some(token) = item_cfg
            .item
            .as_deref()
            .filter(|t| t.trim().is_empty() || t.trim() != *t || t.contains(':'))
        {
            return Err(spec_schema_error(format!(
                "specs.{name}.items.{col_key}.item '{token}' is invalid"
            )));
        }
        let effective_token = item_cfg.effective_item_token(col_key);
        if !seen_item_tokens.insert(effective_token.to_owned()) {
            return Err(spec_schema_error(format!(
                "specs.{name}.items declares duplicate heading token '{effective_token}'"
            )));
        }
        if let Some(ref item_fields) = item_cfg.fields {
            validate_spec_fields_schema(
                item_fields,
                &format!("specs.{name}.items.{col_key}.fields"),
            )?;
        }
    }
    Ok(())
}

/// Validates one `specs.<name>` collection in place and returns its normalized patterns.
fn validate_and_normalize_spec(
    name: &str,
    cfg: &mut SpecConfig,
) -> std::result::Result<Vec<String>, AcddError> {
    if name.trim().is_empty() {
        return Err(spec_schema_error("spec collection name must not be empty"));
    }
    match cfg.base.as_deref() {
        Some(base) if !matches!(base, "contract" | "memory") => {
            return Err(spec_schema_error(format!(
                "specs.{name}.base '{base}' must be 'contract' or 'memory' (multi-hop spec inheritance is forbidden)"
            )));
        }
        Some(_) if cfg.spec_ref.is_some() => {
            return Err(spec_schema_error(format!(
                "specs.{name} cannot declare both 'base' and 'ref' (single-hop inheritance only)"
            )));
        }
        _ => {}
    }
    for pat in cfg.ignore.iter_mut().flatten() {
        let trimmed = pat.trim();
        if trimmed.is_empty() || matches!(trimmed, "." | "..") || trimmed.contains(['/', '\\']) {
            return Err(spec_schema_error(format!(
                "specs.{name}.ignore entry '{pat}' must be a non-empty single-segment directory name or glob"
            )));
        }
        *pat = trimmed.to_owned();
    }
    if cfg.workflow.as_deref().is_some_and(|w| w.trim().is_empty()) {
        return Err(spec_schema_error(format!(
            "specs.{name}.workflow must not be empty when specified"
        )));
    }
    if !(1..=16).contains(&cfg.digits) {
        return Err(spec_schema_error(format!(
            "specs.{name}.digits must be in 1..=16, got {}",
            cfg.digits
        )));
    }
    if let Some(ref fields) = cfg.fields {
        validate_spec_fields_schema(fields, &format!("specs.{name}.fields"))?;
    }
    validate_spec_items_config(name, &cfg.items)?;
    for p in cfg.path.iter_mut().chain(cfg.paths.iter_mut()) {
        *p = normalize_spec_collection_path(p)?;
    }
    let pats: Vec<String> = cfg.patterns().into_iter().map(str::to_owned).collect();
    if pats.is_empty() {
        return Err(spec_schema_error(format!(
            "specs.{name} must configure 'path' or non-empty 'paths'"
        )));
    }
    Ok(pats)
}

/// Reject an empty or whitespace-only configuration value with `WorkflowSchemaInvalid`.
pub fn ensure_not_blank(
    value: &str,
    message: impl Into<String>,
) -> std::result::Result<(), AcddError> {
    if value.trim().is_empty() {
        return Err(AcddError::new(ErrorCode::WorkflowSchemaInvalid, message));
    }
    Ok(())
}
