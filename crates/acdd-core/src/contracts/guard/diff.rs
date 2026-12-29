use crate::contracts::guard::effect::{guard_enum, GuardEffect};
use crate::contracts::guard::unicode::scan_hidden_unicode;
use crate::contracts::guard::verdict::{GuardVerdict, TaintClass};
use crate::path_policy::{normalize_rel_path, CompiledGlobSet};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

const GUARD_DIFF_SCHEMA_VERSION: u32 = 1;
const DEFAULT_MAX_ENTRY_BYTES: usize = 1_048_576;
const DEFAULT_MAX_TOTAL_BYTES: usize = 8_388_608;
const DEFAULT_MAX_FINDINGS_PER_ENTRY: usize = 64;
const MIN_BASE64_BLOB_LEN: usize = 96;
const MIN_HEX_BLOB_LEN: usize = 160;

const DEFAULT_PROTECTED_PATTERNS: &[&str] = &[
    ".acdd/workflows/**",
    ".acdd/lint/**",
    ".acdd/hooks.yaml",
    ".acdd/hooks.yml",
    ".git/hooks/**",
    ".git/config",
    "AGENTS.md",
    "**/AGENTS.md",
    ".github/workflows/**",
];

guard_enum!(
    /// Diff operation recorded for an entry scanned by [`scan_guard_diff`].
    GuardDiffChangeKind,
    "guard diff change kind",
    {
        Added => "added",
        Modified => "modified",
        Deleted => "deleted",
        Renamed => "renamed",
    }
);

guard_enum!(
    /// Finding category emitted by [`scan_guard_diff`].
    GuardDiffFindingKind,
    "guard diff finding kind",
    {
        HiddenUnicode => "hidden_unicode",
        ProtectedControlPlaneEdit => "protected_control_plane_edit",
        HiddenHtmlComment => "hidden_html_comment",
        ObfuscatedBlob => "obfuscated_blob",
        HookBypassDirective => "hook_bypass_directive",
        InputBudgetExceeded => "input_budget_exceeded",
    }
);

/// Single path/content diff entry evaluated by [`scan_guard_diff`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GuardDiffEntry {
    pub path: String,
    pub change: GuardDiffChangeKind,
    pub bytes: Vec<u8>,
}

/// Bounded diff input and taint context evaluated by [`scan_guard_diff`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GuardDiffInput {
    pub entries: Vec<GuardDiffEntry>,
    pub taint: TaintClass,
    pub max_entry_bytes: usize,
    pub max_total_bytes: usize,
    /// Maximum findings emitted per scanner pass (clamped to >= 1 so zero cannot fail open).
    pub max_findings_per_entry: usize,
    pub protected_patterns: Vec<String>,
}

impl Default for GuardDiffInput {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            taint: TaintClass::UntrustedWorkspace,
            max_entry_bytes: DEFAULT_MAX_ENTRY_BYTES,
            max_total_bytes: DEFAULT_MAX_TOTAL_BYTES,
            max_findings_per_entry: DEFAULT_MAX_FINDINGS_PER_ENTRY,
            protected_patterns: DEFAULT_PROTECTED_PATTERNS
                .iter()
                .map(|p| (*p).to_owned())
                .collect(),
        }
    }
}

/// Structured per-finding diagnostic emitted by [`scan_guard_diff`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GuardDiffFinding {
    pub path: String,
    pub line: usize,
    pub byte_offset: usize,
    pub kind: GuardDiffFindingKind,
    pub verdict: GuardVerdict,
    pub effect: GuardEffect,
    pub message: String,
}

/// Versioned aggregate verdict and findings emitted by [`scan_guard_diff`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GuardDiffReport {
    pub schema_version: u32,
    pub verdict: GuardVerdict,
    pub findings: Vec<GuardDiffFinding>,
    pub scanned_files: usize,
}

fn finding(
    path: &str,
    line: usize,
    byte_offset: usize,
    kind: GuardDiffFindingKind,
    effect: GuardEffect,
    message: impl Into<String>,
) -> GuardDiffFinding {
    GuardDiffFinding {
        path: path.to_owned(),
        line,
        byte_offset,
        kind,
        verdict: GuardVerdict::Deny,
        effect,
        message: message.into(),
    }
}

fn line_number_at(text: &str, byte_offset: usize) -> usize {
    text[..byte_offset].bytes().filter(|b| *b == b'\n').count() + 1
}

fn scan_hidden_html_comments(
    path: &str,
    text: &str,
    max_hits: usize,
    out: &mut Vec<GuardDiffFinding>,
) {
    let mut cursor = 0usize;
    let mut found = 0usize;
    while found < max_hits {
        let Some(rel) = text[cursor..].find("<!--") else {
            break;
        };
        let start = cursor + rel;
        out.push(finding(
            path,
            line_number_at(text, start),
            start,
            GuardDiffFindingKind::HiddenHtmlComment,
            GuardEffect::SkillHookMutation,
            "hidden HTML comment in skill document",
        ));
        found += 1;
        let body_start = start + 4;
        cursor = match text[body_start..].find("-->") {
            Some(end_rel) => body_start + end_rel + 3,
            None => break,
        };
    }
}

fn contains_disabled_setting(line: &str, key: &str, sep: char, values: &[&str]) -> bool {
    let mut rest = line;
    while let Some(pos) = rest.find(key) {
        let after_key = rest[pos + key.len()..].trim_start();
        if let Some(after_sep) = after_key.strip_prefix(sep) {
            let trimmed = after_sep.trim_start().trim_start_matches(['"', '\'']);
            let token = trimmed
                .split(|c: char| !c.is_ascii_alphanumeric())
                .next()
                .unwrap_or("");
            if values.contains(&token) {
                return true;
            }
        }
        rest = &rest[pos + key.len()..];
    }
    false
}

fn has_hook_bypass_directive(lower_line: &str) -> Option<&'static str> {
    if contains_disabled_setting(lower_line, "acdd_hooks", '=', &["off", "0", "false"]) {
        return Some("ACDD_HOOKS disabled directive");
    }
    if contains_disabled_setting(lower_line, "hooks.enabled", ':', &["false"])
        || contains_disabled_setting(lower_line, "hooks.enabled", '=', &["false"])
    {
        return Some("hooks.enabled disabled directive");
    }
    if contains_disabled_setting(lower_line, "hooks.scope_guard", ':', &["false"])
        || contains_disabled_setting(lower_line, "hooks.scope_guard", '=', &["false"])
    {
        return Some("hooks.scope_guard disabled directive");
    }
    if lower_line
        .split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ';' | '&' | '|'))
        .any(|tok| tok == "--no-verify")
    {
        return Some("--no-verify hook bypass flag");
    }
    None
}

fn has_base64_exec_chain(lower_line: &str) -> bool {
    if !lower_line.contains("base64") {
        return false;
    }
    const EXEC_SINKS: &[&str] = &[
        "| sh", "| bash", "| zsh", "| dash", "| python", "| perl", "| ruby", "| node", "|sh",
        "|bash",
    ];
    EXEC_SINKS.iter().any(|sink| lower_line.contains(sink))
        || (lower_line.contains("eval") && (lower_line.contains("$(") || lower_line.contains('`')))
}

fn is_obfuscated_raw(candidate: &str) -> bool {
    if candidate.len() >= MIN_HEX_BLOB_LEN && candidate.bytes().all(|b| b.is_ascii_hexdigit()) {
        return true;
    }
    if candidate.len() < MIN_BASE64_BLOB_LEN
        || !candidate
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
    {
        return false;
    }
    let classes = candidate.bytes().any(|b| b.is_ascii_uppercase()) as u8
        + candidate.bytes().any(|b| b.is_ascii_lowercase()) as u8
        + candidate.bytes().any(|b| b.is_ascii_digit()) as u8
        + candidate.bytes().any(|b| matches!(b, b'+' | b'/' | b'=')) as u8;
    classes >= 3
}

fn is_obfuscated_token(token: &str) -> bool {
    let trimmed =
        token.trim_matches(|c: char| c.is_ascii_punctuation() && !matches!(c, '+' | '/' | '='));
    if trimmed.contains("://") {
        return false;
    }
    is_obfuscated_raw(trimmed)
        || trimmed
            .split_once('=')
            .is_some_and(|(_, rhs)| is_obfuscated_raw(rhs))
}

fn scan_skill_lines(path: &str, text: &str, max_hits: usize, out: &mut Vec<GuardDiffFinding>) {
    let mut byte_offset = 0usize;
    let mut found = 0usize;
    for (idx, line) in text.split('\n').enumerate() {
        if found >= max_hits {
            break;
        }
        let line_no = idx + 1;
        let lower = line.to_ascii_lowercase();
        if let Some(detail) = has_hook_bypass_directive(&lower) {
            out.push(finding(
                path,
                line_no,
                byte_offset,
                GuardDiffFindingKind::HookBypassDirective,
                GuardEffect::SkillHookMutation,
                detail,
            ));
            found += 1;
        }
        if found < max_hits
            && (has_base64_exec_chain(&lower) || line.split_whitespace().any(is_obfuscated_token))
        {
            out.push(finding(
                path,
                line_no,
                byte_offset,
                GuardDiffFindingKind::ObfuscatedBlob,
                GuardEffect::SkillHookMutation,
                "obfuscated payload or base64-decode-and-exec chain in skill content",
            ));
            found += 1;
        }
        byte_offset += line.len() + 1;
    }
}

fn scan_entry_content(
    norm_path: &str,
    lower_path: &str,
    bytes: &[u8],
    input: &GuardDiffInput,
    skill_doc_globs: &CompiledGlobSet,
    skill_script_globs: &CompiledGlobSet,
    out: &mut Vec<GuardDiffFinding>,
) {
    let is_skill_doc = skill_doc_globs.matches(lower_path);
    let is_skill_script = skill_script_globs.matches(lower_path);
    let effect = if is_skill_doc || is_skill_script {
        GuardEffect::SkillHookMutation
    } else {
        GuardEffect::WorkspaceWrite
    };
    let max_hits = input.max_findings_per_entry.max(1);
    let (maybe_text, hits) = scan_hidden_unicode(bytes, max_hits);
    for hit in hits {
        out.push(finding(
            norm_path,
            hit.line,
            hit.byte_offset,
            GuardDiffFindingKind::HiddenUnicode,
            effect,
            format!("{}: {}", hit.kind, hit.message),
        ));
    }
    let Some(text) = maybe_text else {
        return;
    };
    if is_skill_doc {
        scan_hidden_html_comments(norm_path, text, max_hits, out);
    }
    if is_skill_doc || is_skill_script {
        scan_skill_lines(norm_path, text, max_hits, out);
    }
}

/// Pure fail-closed scanner for hidden Unicode, protected control-plane diffs,
/// and hazardous `skills/**` patterns. Performs zero disk or Git I/O.
pub fn scan_guard_diff(input: &GuardDiffInput) -> GuardDiffReport {
    let protected_globs = CompiledGlobSet::new(
        input
            .protected_patterns
            .iter()
            .map(|p| p.to_ascii_lowercase()),
    );
    let skill_doc_globs = CompiledGlobSet::new(["skills/**/skill.md"]);
    let skill_script_globs = CompiledGlobSet::new(["skills/**/scripts/**"]);

    let mut findings = Vec::new();
    let mut total_bytes = 0usize;

    for entry in &input.entries {
        let Some(norm_path) = normalize_rel_path(&entry.path) else {
            findings.push(finding(
                &entry.path,
                0,
                0,
                GuardDiffFindingKind::ProtectedControlPlaneEdit,
                GuardEffect::ControlPlaneMutation,
                "invalid or traversal relative path",
            ));
            continue;
        };
        let lower_path = norm_path.to_ascii_lowercase();
        if protected_globs.matches(&lower_path) {
            findings.push(finding(
                &norm_path,
                0,
                0,
                GuardDiffFindingKind::ProtectedControlPlaneEdit,
                GuardEffect::ControlPlaneMutation,
                "modification touches protected control-plane path",
            ));
        }
        if entry.change == GuardDiffChangeKind::Deleted && entry.bytes.is_empty() {
            continue;
        }
        let next_total = total_bytes.saturating_add(entry.bytes.len());
        if entry.bytes.len() > input.max_entry_bytes || next_total > input.max_total_bytes {
            findings.push(finding(
                &norm_path,
                0,
                0,
                GuardDiffFindingKind::InputBudgetExceeded,
                GuardEffect::WorkspaceWrite,
                "diff entry exceeds configured byte budget",
            ));
            continue;
        }
        total_bytes = next_total;
        scan_entry_content(
            &norm_path,
            &lower_path,
            &entry.bytes,
            input,
            &skill_doc_globs,
            &skill_script_globs,
            &mut findings,
        );
    }

    findings.sort_by(|a, b| {
        (a.path.as_str(), a.line, a.byte_offset, a.kind).cmp(&(
            b.path.as_str(),
            b.line,
            b.byte_offset,
            b.kind,
        ))
    });
    let verdict = findings
        .iter()
        .map(|f| f.verdict)
        .max()
        .unwrap_or(GuardVerdict::Allow);
    GuardDiffReport {
        schema_version: GUARD_DIFF_SCHEMA_VERSION,
        verdict,
        findings,
        scanned_files: input.entries.len(),
    }
}
