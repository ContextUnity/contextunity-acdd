//! `arch.language_hardcode`: string literals in configured zones that repeat language knowledge.

use crate::ast::literals::for_each_string_literal;
use crate::db::lint::design_depth::common::push_violation;
use crate::db::lint::types::{
    is_archived_path, is_generated_path, ArchSourceProvider, LintIndexData, LintViolation,
};
use crate::db::source::VerifiedSourceCache;
use crate::languages::vocabulary::{loaded, Knowledge};
use acdd_core::lint::{ArchitectureConfig, BuiltinRuleId, RuleOption, ZoneSelector};
use anyhow::{bail, Result};
use rusqlite::Connection;
use std::collections::BTreeMap;

/// Reports each constant string literal of a production file in a zone of the rule's `zones` option that equals
/// a grammar node kind, keyword, language id, or declared syntax token of a loaded language, one finding per
/// occurrence. Only files of profiles declaring string literals are read. In-memory evaluation
/// (`acdd lint eval`) takes every fixture file as a member of the configured zones.
pub(in crate::db::lint) fn collect_language_hardcode(
    conn: &Connection,
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    sources: ArchSourceProvider<'_>,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let rule = arch.settings.rule(BuiltinRuleId::ArchLanguageHardcode);
    let in_memory = matches!(sources, ArchSourceProvider::InMemory(_));
    if !rule.enabled() || (rule.names(RuleOption::Zones).is_empty() && !in_memory) {
        return Ok(());
    }
    if matches!(sources, ArchSourceProvider::Disk(None)) {
        bail!(
            "rule '{}' requires workspace_root for digest-verified source reads",
            BuiltinRuleId::ArchLanguageHardcode
        );
    }
    let zones = ZoneSelector {
        zones: rule.names(RuleOption::Zones).to_vec(),
        ..ZoneSelector::default()
    };
    let vocabulary = loaded();
    let mut cache = VerifiedSourceCache::new();
    for (path, file) in &index.files {
        let profile = file.language.as_deref().and_then(crate::languages::by_id);
        let Some(profile) = profile.filter(|p| {
            p.has_grammar()
                && p.syntax_grammar_spec()
                    .is_some_and(|spec| spec.string_literals.is_some())
        }) else {
            continue;
        };
        let production =
            !is_archived_path(path) && !is_generated_path(path) && !index.is_file_test(path);
        let in_zone = in_memory || zones.matches_path(path, &arch.zones);
        if !(production && in_zone && index.scope.in_scope(path)) {
            continue;
        }
        let source = sources.read_source(conn, &mut cache, index, path)?;
        // A file whose parse has errors has no literals here; `syntax.parse` reports it.
        for_each_string_literal(profile, path, &source, |line, column, text| {
            let Some(matches) = vocabulary
                .get(text)
                .filter(|_| !index.is_test_location(path, line))
            else {
                return;
            };
            let mut by_knowledge: BTreeMap<Knowledge, Vec<&str>> = BTreeMap::new();
            for &(knowledge, language) in matches {
                by_knowledge.entry(knowledge).or_default().push(language);
            }
            let repeated: Vec<String> = by_knowledge
                .iter()
                .map(|(knowledge, languages)| {
                    format!("{} of {}", knowledge.label(), languages.join(", "))
                })
                .collect();
            let message = format!(
                "string literal {text:?} repeats language knowledge: {}",
                repeated.join("; ")
            );
            let loc = (path.clone(), Some(line), None, None);
            let fix = rule.decl.fix;
            push_violation(
                violations,
                arch,
                BuiltinRuleId::ArchLanguageHardcode,
                loc,
                message,
                fix,
            )
            .column = Some(column);
        })?;
    }
    Ok(())
}
