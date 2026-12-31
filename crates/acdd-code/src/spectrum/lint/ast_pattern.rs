//! `ast_pattern` rule evaluation shared by persisted lint, `acdd lint eval`, and live edit pulse.
//!
//! Every leaf pattern of every active rule runs in one parse per file; combinators then compose the
//! exact byte spans through `AstPatternSpec::eval`, and `from` node scope admits matches by line.

use super::catalog::membership::SelectorPaths;
use super::catalog::rules::{push_arch_violation, LoadedRule};
use super::types::{ArchSourceProvider, IndexedNode, LintIndexData, LintViolation};
use crate::ast::search::{search_matchers_in_source, PreparedAstMatcher, SearchPage};
use crate::ast::SEARCH_MATCH_HORIZON;
use crate::lint_contract::{ArchitectureConfig, AstMatch, AstPatternSpec, ZoneSelector};
use crate::store::lattice::LintLattice;
use crate::store::source::VerifiedSourceCache;
use anyhow::{bail, Context, Result};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::ops::{Range, RangeInclusive};
use std::path::Path;

fn compile_ast_matcher(lang: &str, pattern: &str, sample: &str) -> Result<PreparedAstMatcher> {
    let mut matcher = PreparedAstMatcher::new(lang, pattern)?;
    matcher.required_anchors(sample)?;
    Ok(matcher)
}

/// Predicate: `node` spans every line of the match and satisfies the node-scoped `from` selector.
pub(crate) fn scoped_node_covers<'a>(
    from: &'a SelectorPaths<'a>,
    lang: Option<&'a str>,
    lines: RangeInclusive<usize>,
) -> impl Fn(&IndexedNode) -> bool + 'a {
    move |node| {
        node.line <= *lines.start()
            && *lines.end() <= node.end_line
            && from.matches_node(node, lang)
    }
}

pub(crate) struct CompiledAstRule<'a> {
    loaded: &'a LoadedRule,
    spec: &'a AstPatternSpec,
    matchers: Vec<(&'a str, PreparedAstMatcher)>,
}

pub(crate) struct AstPatternFileCandidate<'a> {
    pub(crate) path: &'a str,
    pub(crate) lang: &'a str,
    pub(crate) file_is_test: bool,
}

/// Files of one language sharing a grammar (the extension picks the grammar variant).
type GroupKey<'a> = (&'a str, &'a str);

/// Compiled rules and their files per (language, extension) group.
pub(crate) type CompiledByGroup<'a> = (
    BTreeMap<GroupKey<'a>, Vec<CompiledAstRule<'a>>>,
    BTreeMap<GroupKey<'a>, BTreeMap<&'a str, Vec<usize>>>,
);

fn files_by_group<'a>(
    loaded: &LoadedRule,
    from: &ZoneSelector,
    arch: &ArchitectureConfig,
    candidates: &[AstPatternFileCandidate<'a>],
) -> BTreeMap<GroupKey<'a>, Vec<&'a str>> {
    let from = SelectorPaths::new(from, &arch.zones);
    let mut groups: BTreeMap<GroupKey<'a>, Vec<&'a str>> = BTreeMap::new();
    for cand in candidates {
        if (!loaded.spec.include_tests && cand.file_is_test)
            || crate::languages::by_id(cand.lang).is_none()
            || !from.matches_file(cand.path, Some(cand.lang))
        {
            continue;
        }
        let extension = Path::new(cand.path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default();
        groups
            .entry((cand.lang, extension))
            .or_default()
            .push(cand.path);
    }
    groups
}

/// Compiles every leaf of `spec` for one (rule, grammar) group; the error names the rule and file.
fn compile_group<'a>(
    id: &str,
    spec: &'a AstPatternSpec,
    lang: &str,
    sample: &str,
) -> Result<Vec<(&'a str, PreparedAstMatcher)>> {
    let leaves = spec.leaves().into_iter();
    leaves
        .map(|leaf| Ok((leaf, compile_ast_matcher(lang, leaf, sample)?)))
        .collect::<Result<_>>()
        .with_context(|| format!("ast_pattern rule '{id}' cannot compile for '{sample}'"))
}

/// Compiles per (rule, grammar): a failing pair is skipped, or fails closed when `strict_errors`
/// and the rule names its languages explicitly (or no pair of the rule compiles).
pub(crate) fn compile_rules<'a>(
    arch: &ArchitectureConfig,
    ast_rules: &[&'a LoadedRule],
    candidates: &[AstPatternFileCandidate<'a>],
    strict_errors: bool,
) -> Result<CompiledByGroup<'a>> {
    let mut by_group_rules: BTreeMap<GroupKey<'a>, Vec<CompiledAstRule<'a>>> = BTreeMap::new();
    let mut by_group_files: BTreeMap<GroupKey<'a>, BTreeMap<&'a str, Vec<usize>>> = BTreeMap::new();
    for &loaded in ast_rules {
        let (Some(from), Some(pattern)) = (&loaded.spec.from, &loaded.spec.ast_pattern) else {
            continue;
        };
        let fail_fast = strict_errors && !from.languages.is_empty();
        let (mut compiled_any, mut first_err) = (false, None);
        for (key, paths) in files_by_group(loaded, from, arch, candidates) {
            match compile_group(&loaded.spec.id, pattern, key.0, paths[0]) {
                Ok(matchers) => {
                    compiled_any = true;
                    let rules = by_group_rules.entry(key).or_default();
                    let files = by_group_files.entry(key).or_default();
                    paths
                        .iter()
                        .for_each(|p| files.entry(p).or_default().push(rules.len()));
                    rules.push(CompiledAstRule {
                        loaded,
                        spec: pattern,
                        matchers,
                    });
                }
                Err(err) if fail_fast => return Err(err),
                Err(err) => {
                    first_err.get_or_insert(err);
                }
            }
        }
        if let (true, false, Some(err)) = (strict_errors, compiled_any, first_err) {
            return Err(err);
        }
    }
    Ok((by_group_rules, by_group_files))
}

/// Exact leaf spans per rule slot for one file, from a single parse of every active leaf matcher.
type LeafSpans<'a> = BTreeMap<usize, HashMap<&'a str, Vec<AstMatch>>>;

fn ensure_complete(id: &str, page: &SearchPage, path: &str, limit: usize) -> Result<()> {
    if page.work_limited {
        bail!("ast_pattern rule '{id}' hit AST search work limit/timeout on '{path}'");
    }
    if !page.complete {
        bail!("ast_pattern rule '{id}' returned incomplete AST search results (limit {limit}) on '{path}'");
    }
    Ok(())
}

fn search_file<'a>(
    rules: &mut [CompiledAstRule<'a>],
    slots: &[usize],
    source: &str,
    path: &str,
    (limit, timeout, strict): (usize, std::time::Duration, bool),
) -> Result<LeafSpans<'a>> {
    let mut owners: Vec<(usize, &'a str)> = Vec::new();
    let mut active: Vec<&mut PreparedAstMatcher> = Vec::new();
    for (slot, rule) in rules
        .iter_mut()
        .enumerate()
        .filter(|(s, _)| slots.contains(s))
    {
        for (leaf, matcher) in &mut rule.matchers {
            owners.push((slot, *leaf));
            active.push(matcher);
        }
    }
    let deadline = std::time::Instant::now() + timeout;
    let pages = search_matchers_in_source(&mut active, source, path, limit, deadline)?;
    let mut spans = LeafSpans::new();
    for entry in pages {
        let (slot, leaf) = owners[entry.matcher_index];
        if strict {
            ensure_complete(&rules[slot].loaded.spec.id, &entry.page, path, limit)?;
        }
        spans
            .entry(slot)
            .or_default()
            .insert(leaf, entry.page.ast_matches);
    }
    Ok(spans)
}

/// Kept spans of one rule with their 1-based start lines (spans are sorted, so lines count forward).
fn rule_hits(
    spec: &AstPatternSpec,
    leaf_spans: &HashMap<&str, Vec<AstMatch>>,
    source: &str,
) -> Vec<(usize, Range<usize>)> {
    let (mut pos, mut line) = (0, 1);
    let spans = spec.eval(&|leaf| leaf_spans.get(leaf).cloned().unwrap_or_default());
    spans
        .into_iter()
        .map(|span| {
            line += source.as_bytes()[pos..span.start]
                .iter()
                .filter(|&&b| b == b'\n')
                .count();
            pos = span.start;
            (line, span)
        })
        .collect()
}

/// Searches every file of the `compile_rules` groups within `limits` (match limit, timeout,
/// strict errors) and reports each kept match.
///
/// `in_node_scope` runs only for rules whose `from` selector is node-scoped.
pub(crate) fn run_ast_pattern_rules_on_files<'a>(
    (by_group_rules, by_group_files): CompiledByGroup<'a>,
    zones: &BTreeMap<String, Vec<String>>,
    limits: (usize, std::time::Duration, bool),
    mut read_source: impl FnMut(&str) -> Result<std::borrow::Cow<'a, str>>,
    mut is_test_line: impl FnMut(&str, usize) -> bool,
    mut in_node_scope: impl FnMut(&SelectorPaths<'_>, &str, RangeInclusive<usize>) -> bool,
    mut on_match: impl FnMut(&'a LoadedRule, &'a str, usize, &str),
) -> Result<()> {
    for (group, mut rules_for_lang) in by_group_rules {
        let Some(file_map) = by_group_files.get(&group) else {
            continue;
        };
        for (&path, rule_slots) in file_map {
            let source = read_source(path)?;
            let found = search_file(&mut rules_for_lang, rule_slots, &source, path, limits)?;
            for (slot, leaf_spans) in found {
                let rule = &rules_for_lang[slot];
                let spec = &rule.loaded.spec;
                let node_scoped = spec
                    .from
                    .as_ref()
                    .filter(|from| from.has_node_scope())
                    .map(|from| SelectorPaths::new(from, zones));
                for (line, span) in rule_hits(rule.spec, &leaf_spans, &source) {
                    let end_line = line + source[span.clone()].matches('\n').count();
                    if (!spec.include_tests && is_test_line(path, line))
                        || node_scoped
                            .as_ref()
                            .is_some_and(|from| !in_node_scope(from, path, line..=end_line))
                    {
                        continue;
                    }
                    on_match(rule.loaded, path, line, source[span].trim());
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn eval_ast_patterns_batched(
    conn: &dyn LintLattice,
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    ast_rules: &[&LoadedRule],
    sources: ArchSourceProvider<'_>,
    source_cache: &mut VerifiedSourceCache,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let (match_limit, timeout) = (
        SEARCH_MATCH_HORIZON,
        acdd_core::contracts::limits::ast::AST_FILE_SEARCH_TIMEOUT,
    );
    if ast_rules.is_empty() {
        return Ok(());
    }
    if matches!(sources, ArchSourceProvider::Disk(None)) {
        bail!(
            "ast_pattern rule '{}' requires workspace_root for digest-verified source reads",
            ast_rules[0].spec.id
        );
    }

    let candidates: Vec<AstPatternFileCandidate<'_>> = index
        .files
        .iter()
        .filter_map(|(path, info)| {
            let lang = (!info.role.is_archive() && index.scope.in_scope(path))
                .then_some(info.language.map(|l| l.as_str()))
                .flatten()?;
            Some(AstPatternFileCandidate {
                path: path.as_str(),
                lang,
                file_is_test: index.is_file_test(path),
            })
        })
        .collect();

    // Sources are read and digest-verified sequentially (the connection never enters the parallel
    // section); workers then evaluate small file chunks, each compiling its own matchers. The global
    // compile already enforced strict errors, so a chunk skips the (rule, grammar) pairs it skipped.
    let (_, files_by_group) = compile_rules(arch, ast_rules, &candidates, true)?;
    let mut preloaded: HashMap<&str, String> = HashMap::new();
    for path in files_by_group.values().flat_map(BTreeMap::keys) {
        if !preloaded.contains_key(path) {
            let source = sources.read_source(conn, source_cache, index, path)?;
            preloaded.insert(path, source.into_owned());
        }
    }
    let searched: Vec<AstPatternFileCandidate<'_>> = (candidates.into_iter())
        .filter(|cand| preloaded.contains_key(cand.path))
        .collect();
    let chunk_len = searched
        .len()
        .div_ceil(rayon::current_num_threads() * 8)
        .max(1);
    let chunks: Vec<Vec<LintViolation>> = searched
        .par_chunks(chunk_len)
        .map(|chunk| {
            let mut found = Vec::new();
            run_ast_pattern_rules_on_files(
                compile_rules(arch, ast_rules, chunk, false)?,
                &arch.zones,
                (match_limit, timeout, true),
                |path| Ok(std::borrow::Cow::Borrowed(preloaded[path].as_str())),
                |path, line| index.is_test_location(path, line),
                |from, path, lines| {
                    let covers = scoped_node_covers(from, index.file_language(path), lines);
                    index.any_file_node(path, covers)
                },
                |loaded, path, line, matched_text| {
                    let msg = format!("forbidden AST pattern match `{matched_text}`");
                    let p = path.to_owned();
                    push_arch_violation(&mut found, loaded, p, Some(line), msg, None, None);
                },
            )?;
            Ok(found)
        })
        .collect::<Result<_>>()?;
    violations.extend(chunks.into_iter().flatten());
    Ok(())
}
