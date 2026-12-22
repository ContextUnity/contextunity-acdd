mod anchors;
mod budget;
pub mod pattern;
use budget::SearchBudget;
use pattern::{prepare_search_pattern, PatternMode, PatternSearchDiagnostic, PreparedPattern};

use super::syntax::text;
use crate::languages::types::{CompiledSyntaxGrammar, KindFlag};
use crate::languages::{self, AstSearchCapabilities, LanguageProfile};
#[cfg(feature = "lint")]
use acdd_lint::AstMatch;
pub(crate) use anchors::source_may_decode_literal;
pub(crate) use anchors::source_satisfies_anchors as matchers_satisfy_anchors;
use anchors::{extract_required_anchors, source_satisfies_anchors};
use anyhow::{bail, Context, Result};
use serde_json::json;
use std::sync::Arc;
use tree_sitter::{Node as Syntax, Parser, Tree};

/// Maximum number of AST matches accepted in a search page or offset window.
pub const SEARCH_MATCH_HORIZON: usize = 10_000;

struct StructuralMatchOptions<'a> {
    capabilities: &'a AstSearchCapabilities,
    syntax: Option<&'a CompiledSyntaxGrammar>,
    declaration_root: bool,
    declaration_prefix_end: Option<usize>,
}

fn structural_match(
    pattern: Syntax<'_>,
    target: Syntax<'_>,
    ps: &str,
    source: &str,
    captures: &mut serde_json::Map<String, serde_json::Value>,
    budget: &mut SearchBudget,
    options: StructuralMatchOptions<'_>,
) -> bool {
    if !budget.step() {
        return false;
    }
    let token = text(pattern, ps);
    if token.starts_with("__ACDD_META_") && pattern.named_child_count() == 0 {
        let name = token.trim_start_matches("__ACDD_META_");
        if name.is_empty() {
            return true;
        }
        let value = json!(text(target, source));
        return match captures.get(name) {
            Some(old) => *old == value,
            None => {
                captures.insert(name.into(), value);
                true
            }
        };
    }
    if pattern.kind() != target.kind() {
        return false;
    }
    if pattern.child_count() == 0 {
        return token == text(target, source);
    }
    let is_comment = |n: Syntax<'_>| {
        options
            .syntax
            .is_some_and(|s| s.has_flag(n.kind_id(), KindFlag::Comment))
    };
    let omit_declaration_body = options
        .capabilities
        .declaration_kinds
        .contains(&pattern.kind())
        && (options.declaration_root
            || pattern.named_children(&mut pattern.walk()).any(|child| {
                options
                    .capabilities
                    .declaration_body_kinds
                    .contains(&child.kind())
                    && child.named_children(&mut child.walk()).all(is_comment)
            }));
    let mut pc = pattern.walk();
    let p: Vec<_> = pattern
        .children(&mut pc)
        .take_while(|n| {
            options
                .declaration_prefix_end
                .is_none_or(|end| n.start_byte() < end)
        })
        .filter(|n| {
            !is_comment(*n)
                && !(omit_declaration_body
                    && options
                        .capabilities
                        .declaration_body_kinds
                        .contains(&n.kind()))
        })
        .collect();
    let mut tc = target.walk();
    let mut t: Vec<_> = target
        .children(&mut tc)
        .filter(|n| {
            !is_comment(*n)
                && !(omit_declaration_body
                    && options
                        .capabilities
                        .declaration_body_kinds
                        .contains(&n.kind()))
        })
        .collect();
    if options.declaration_prefix_end.is_some() {
        t.truncate(p.len());
    }
    fn match_wildcard_sequence(
        name: &str,
        slices: (&[Syntax<'_>], &[Syntax<'_>]),
        sources: (&str, &str),
        caps: &mut serde_json::Map<String, serde_json::Value>,
        budget: &mut SearchBudget,
        options: (&AstSearchCapabilities, Option<&CompiledSyntaxGrammar>),
    ) -> bool {
        let (p_rest, t) = slices;
        let (ps, ts) = sources;
        for count in 0..=t.len() {
            if !budget.step() {
                return false;
            }
            let mut branch = caps.clone();
            if !name.is_empty() {
                let value = if count == 0 {
                    ""
                } else {
                    &ts[t[0].start_byte()..t[count - 1].end_byte()]
                };
                if branch.get(name).is_some_and(|v| v != value) {
                    continue;
                }
                branch.insert(name.into(), json!(value));
            }
            if sequence(p_rest, &t[count..], ps, ts, &mut branch, budget, options) {
                *caps = branch;
                return true;
            }
        }
        false
    }

    fn sequence(
        p: &[Syntax<'_>],
        t: &[Syntax<'_>],
        ps: &str,
        ts: &str,
        caps: &mut serde_json::Map<String, serde_json::Value>,
        budget: &mut SearchBudget,
        options: (&AstSearchCapabilities, Option<&CompiledSyntaxGrammar>),
    ) -> bool {
        if !budget.step() {
            return false;
        }
        if p.is_empty() {
            return t.is_empty();
        }
        // Only a leaf token is a wildcard; a container whose text merely starts with the marker is not.
        let leaf = (p[0].child_count() == 0).then(|| text(p[0], ps));
        if let Some(name) = leaf.and_then(|t| t.strip_prefix("__ACDD_MANY_")) {
            return match_wildcard_sequence(name, (&p[1..], t), (ps, ts), caps, budget, options);
        }
        if t.is_empty()
            || !structural_match(
                p[0],
                t[0],
                ps,
                ts,
                caps,
                budget,
                StructuralMatchOptions {
                    capabilities: options.0,
                    syntax: options.1,
                    declaration_root: false,
                    declaration_prefix_end: None,
                },
            )
        {
            return false;
        }
        sequence(&p[1..], &t[1..], ps, ts, caps, budget, options)
    }
    sequence(
        &p,
        &t,
        ps,
        source,
        captures,
        budget,
        (options.capabilities, options.syntax),
    )
}

/// A page of AST matches together with the traversal and work-limit status.
pub struct SearchPage {
    /// Match records returned for this page.
    pub items: Vec<serde_json::Value>,
    /// Byte spans of each item, in the same order.
    pub spans: Vec<std::ops::Range<usize>>,
    /// Span, parent span, and `$VAR` bindings of each item, in the same order.
    #[cfg(feature = "lint")]
    pub ast_matches: Vec<AstMatch>,
    /// Number of matching syntax nodes observed while producing the page.
    pub matched: usize,
    /// Whether the syntax tree was fully traversed for this query.
    pub complete: bool,
    /// Whether a parser or traversal budget stopped the search early.
    pub work_limited: bool,
}

impl SearchPage {
    fn new(
        items: Vec<serde_json::Value>,
        spans: Vec<std::ops::Range<usize>>,
        #[cfg(feature = "lint")] ast_matches: Vec<AstMatch>,
        matched: usize,
        complete: bool,
        work_limited: bool,
    ) -> Self {
        Self {
            items,
            spans,
            #[cfg(feature = "lint")]
            ast_matches,
            matched,
            complete,
            work_limited,
        }
    }

    /// Iterates `(byte_span, item)` pairs in match order.
    pub fn iter_matches(
        &self,
    ) -> impl Iterator<Item = (&std::ops::Range<usize>, &serde_json::Value)> {
        self.spans.iter().zip(self.items.iter())
    }

    fn limited() -> Self {
        #[cfg(feature = "lint")]
        return Self::new(Vec::new(), Vec::new(), Vec::new(), 0, false, true);
        #[cfg(not(feature = "lint"))]
        return Self::new(Vec::new(), Vec::new(), 0, false, true);
    }

    fn empty() -> Self {
        #[cfg(feature = "lint")]
        return Self::new(Vec::new(), Vec::new(), Vec::new(), 0, true, false);
        #[cfg(not(feature = "lint"))]
        return Self::new(Vec::new(), Vec::new(), 0, true, false);
    }
}

/// Extracts target symbol name from a search pattern if the pattern's root AST node
/// is strictly an indexed top-level declaration kind (never assignments, variable
/// bindings, calls, or expressions).
pub fn pattern_symbol_name(pattern: &str, language: &str) -> Result<Option<String>> {
    let profile = languages::require(language)?;
    let mut parser = profile.create_parser("__acdd_pattern__")?;
    let mut budget = SearchBudget::unbounded();
    let prepared = match prepare_search_pattern(&mut parser, profile, pattern, &mut budget) {
        Ok(Some(prepared)) => prepared,
        Ok(None) => return Ok(None),
        Err(error) if error.downcast_ref::<PatternSearchDiagnostic>().is_some() => {
            let mut grammars = vec![profile.grammar("__acdd_pattern__")];
            for extension in profile.extensions() {
                let grammar = profile.grammar(&format!("__acdd_pattern__.{extension}"));
                if grammars.contains(&grammar) {
                    continue;
                }
                parser.set_language(&grammar)?;
                grammars.push(grammar);
                match prepare_search_pattern(&mut parser, profile, pattern, &mut budget) {
                    Ok(Some(_)) => return Ok(None),
                    Ok(None) => {}
                    Err(alternate)
                        if alternate
                            .downcast_ref::<PatternSearchDiagnostic>()
                            .is_some() => {}
                    Err(alternate) => return Err(alternate),
                }
            }
            return Err(error);
        }
        Err(error) => return Err(error),
    };
    let Some(node) = prepared.node(profile) else {
        return Ok(None);
    };
    if !profile
        .ast_search_capabilities()
        .declaration_kinds
        .contains(&node.kind())
    {
        return Ok(None);
    }
    if profile.symbol_with_source(node, &prepared.source).is_none() {
        return Ok(None);
    }
    Ok(profile
        .symbol_name(node, &prepared.source)
        .filter(|name| !name.contains("__ACDD_"))
        .map(str::to_owned))
}

struct PreparedVariant {
    prepared: PreparedPattern,
    required_anchors: Vec<String>,
}

/// Reusable compiled structural AST pattern matcher for multi-file queries.
///
/// Compiles `PreparedPattern` and initializes `tree_sitter::Parser` once per distinct
/// language grammar, and extracts restrictive literal identifier anchors for 100%-recall
/// candidate prefiltering before parsing candidate files.
pub struct PreparedAstMatcher {
    profile: &'static dyn LanguageProfile,
    pattern: String,
    parser: Parser,
    active_grammar: Option<tree_sitter::Language>,
    prepared_by_grammar: Vec<(tree_sitter::Language, PreparedVariant)>,
}

/// Result for one matcher in a batched single-parse source scan.
pub struct AstBatchMatch {
    /// Zero-based index of the matcher in the input slice.
    pub matcher_index: usize,
    /// Search result page for this matcher on the parsed source.
    pub page: SearchPage,
}

#[derive(Clone, Copy)]
struct TreeMatchTarget<'a> {
    source: &'a str,
    path: &'a str,
    offset: usize,
    limit: usize,
}

/// One matcher's state in a shared tree walk: its pattern, its own budget, and the page collected so far.
struct TreeWalk<'v> {
    variant: &'v PreparedVariant,
    pattern: Syntax<'v>,
    capabilities: AstSearchCapabilities,
    syntax: Option<Arc<CompiledSyntaxGrammar>>,
    budget: SearchBudget,
    matches: Vec<serde_json::Value>,
    spans: Vec<std::ops::Range<usize>>,
    #[cfg(feature = "lint")]
    ast_matches: Vec<AstMatch>,
    matched_count: usize,
    page: Option<SearchPage>,
}

impl<'v> TreeWalk<'v> {
    fn new(
        profile: &dyn LanguageProfile,
        variant: &'v PreparedVariant,
        budget: SearchBudget,
    ) -> Result<Self> {
        let pattern = (variant.prepared.node(profile)).context("search pattern root is empty")?;
        let syntax = profile
            .syntax_grammar_spec_for_language(&pattern.language())
            .and_then(|spec| spec.compile_cached(&pattern.language()).ok()); // allow-discard: tree walk falls back without grammar
        Ok(Self {
            variant,
            pattern,
            capabilities: profile.ast_search_capabilities(),
            syntax,
            budget,
            matches: Vec::new(),
            spans: Vec::new(),
            #[cfg(feature = "lint")]
            ast_matches: Vec::new(),
            matched_count: 0,
            page: None,
        })
    }

    fn record_match(
        &mut self,
        node: Syntax<'_>,
        target: &TreeMatchTarget<'_>,
        captures: serde_json::Map<String, serde_json::Value>,
        bounded: bool,
    ) -> bool {
        self.matched_count += 1;
        if self.matched_count <= target.offset {
            return false;
        }
        if self.matches.len() == target.limit {
            return true;
        }
        let span = node.byte_range();
        self.spans.push(span.clone());
        #[cfg(feature = "lint")]
        {
            let bindings = (captures.iter())
                .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
                .collect();
            self.ast_matches.push(AstMatch {
                span,
                parent_span: node.parent().map(|parent| parent.byte_range()),
                bindings,
            });
        }
        self.matches.push(json!({"path":target.path,"line":node.start_position().row+1,"end_line":node.end_position().row+1,"text":text(node,target.source),"captures":captures}));
        !bounded && self.matches.len() >= target.limit
    }

    /// Matches `node`, the `visited`-th node of the walk; `false` once this walk's page is final.
    fn visit(&mut self, node: Syntax<'_>, visited: usize, target: &TreeMatchTarget<'_>) -> bool {
        let bounded = self.budget.deadline.is_some();
        if !self.budget.step() || (bounded && visited > 100_000) {
            return self.finish(false, true);
        }
        let mut captures = serde_json::Map::new();
        let matched = structural_match(
            self.pattern,
            node,
            &self.variant.prepared.source,
            target.source,
            &mut captures,
            &mut self.budget,
            StructuralMatchOptions {
                capabilities: &self.capabilities,
                syntax: self.syntax.as_deref(),
                declaration_root: self.variant.prepared.mode == PatternMode::Declaration,
                declaration_prefix_end: self.variant.prepared.declaration_prefix_end,
            },
        );
        if self.budget.exhausted {
            return self.finish(false, true);
        }
        if matched && self.record_match(node, target, captures, bounded) {
            return self.finish(false, false);
        }
        true
    }

    fn finish(&mut self, complete: bool, work_limited: bool) -> bool {
        let items = std::mem::take(&mut self.matches);
        let spans = std::mem::take(&mut self.spans);
        #[cfg(feature = "lint")]
        let page = SearchPage::new(
            items,
            spans,
            std::mem::take(&mut self.ast_matches),
            self.matched_count,
            complete,
            work_limited,
        );
        #[cfg(not(feature = "lint"))]
        let page = SearchPage::new(items, spans, self.matched_count, complete, work_limited);
        self.page = Some(page);
        false
    }

    /// The final page; a walk still active when the tree ran out traversed it completely.
    fn into_page(mut self) -> SearchPage {
        if self.page.is_none() {
            self.finish(true, false);
        }
        self.page.expect("page finished")
    }
}

/// Walks `tree` once in pre-order over named nodes, visiting each still-active walk at every node, so the tree is
/// traversed once for all matchers of a file.
fn walk_tree(tree: &Tree, target: &TreeMatchTarget<'_>, walks: &mut [TreeWalk<'_>]) {
    let mut active: Vec<usize> = (0..walks.len()).collect();
    let mut stack = vec![tree.root_node()];
    let mut visited = 0;
    while let Some(node) = stack.pop().filter(|_| !active.is_empty()) {
        visited += 1;
        active.retain(|&i| walks[i].visit(node, visited, target));
        let (mut cursor, start) = (node.walk(), stack.len());
        stack.extend(node.named_children(&mut cursor));
        stack[start..].reverse();
    }
}

fn evaluate_active_matchers(
    matchers: &mut [&mut PreparedAstMatcher],
    active_indices: &[usize],
    grammar: &tree_sitter::Language,
    existing_tree: Option<&Tree>,
    target: TreeMatchTarget<'_>,
    deadline: std::time::Instant,
    pages: &mut [Option<SearchPage>],
) -> Result<()> {
    let owned = if existing_tree.is_none() {
        let mut parse_budget = SearchBudget::bounded(deadline);
        let first_idx = active_indices[0];
        if parse_budget.prepare_parser(&mut matchers[first_idx].parser) {
            matchers[first_idx].parser.parse(target.source, None)
        } else {
            None
        }
    } else {
        None
    };
    let Some(tree) = existing_tree.or(owned.as_ref()) else {
        for &idx in active_indices {
            pages[idx] = Some(SearchPage::limited());
        }
        return Ok(());
    };
    let mut walks = (active_indices.iter())
        .map(|&idx| {
            let matcher = &matchers[idx];
            let variant = &(matcher.prepared_by_grammar.iter())
                .find(|(cached, _)| cached == grammar)
                .expect("variant prepared above")
                .1;
            TreeWalk::new(matcher.profile, variant, SearchBudget::bounded(deadline))
        })
        .collect::<Result<Vec<_>>>()?;
    walk_tree(tree, &target, &mut walks);
    for (&idx, walk) in active_indices.iter().zip(walks) {
        pages[idx] = Some(walk.into_page());
    }
    Ok(())
}

/// Evaluates multiple same-language `PreparedAstMatcher`s against `source`, parsing at most once.
pub fn search_matchers_in_source(
    matchers: &mut [&mut PreparedAstMatcher],
    source: &str,
    path: &str,
    limit: usize,
    deadline: std::time::Instant,
) -> Result<Vec<AstBatchMatch>> {
    search_matchers_with_tree(matchers, None, source, path, limit, deadline)
}

/// Evaluates multiple same-language `PreparedAstMatcher`s against an already-parsed `tree`.
pub(crate) fn search_matchers_in_tree(
    matchers: &mut [&mut PreparedAstMatcher],
    tree: &Tree,
    source: &str,
    path: &str,
    limit: usize,
    deadline: std::time::Instant,
) -> Result<Vec<AstBatchMatch>> {
    search_matchers_with_tree(matchers, Some(tree), source, path, limit, deadline)
}

fn search_matchers_with_tree(
    matchers: &mut [&mut PreparedAstMatcher],
    existing_tree: Option<&Tree>,
    source: &str,
    path: &str,
    limit: usize,
    deadline: std::time::Instant,
) -> Result<Vec<AstBatchMatch>> {
    anyhow::ensure!(
        limit > 0 && limit <= SEARCH_MATCH_HORIZON,
        "AST search limit must be 1..=10000; narrow path or pattern"
    );
    if matchers.is_empty() {
        return Ok(Vec::new());
    }
    let expected_lang = matchers[0].profile.id();
    let mut pages: Vec<Option<SearchPage>> = (0..matchers.len()).map(|_| None).collect();
    let mut active_indices: Vec<usize> = Vec::new();
    let mut active_grammar: Option<tree_sitter::Language> = None;

    for (idx, matcher) in matchers.iter_mut().enumerate() {
        anyhow::ensure!(
            matcher.profile.id() == expected_lang,
            "batched AST search requires uniform language '{}' (got '{}')",
            expected_lang,
            matcher.profile.id()
        );
        let mut prep_budget = SearchBudget::bounded(deadline);
        if matcher.prepare_variant(path, &mut prep_budget)?.is_none() {
            pages[idx] = Some(SearchPage::limited());
            continue;
        }
        let grammar = matcher.profile.grammar(path);
        let active = active_grammar.get_or_insert_with(|| grammar.clone());
        let variant = &matcher
            .prepared_by_grammar
            .iter()
            .find(|(cached, _)| *cached == *active)
            .expect("variant prepared above")
            .1;
        if source_satisfies_anchors(matcher.profile, &variant.required_anchors, source) {
            active_indices.push(idx);
        } else {
            pages[idx] = Some(SearchPage::empty());
        }
    }

    if let Some(grammar) = active_grammar.filter(|_| !active_indices.is_empty()) {
        evaluate_active_matchers(
            matchers,
            &active_indices,
            &grammar,
            existing_tree,
            TreeMatchTarget {
                source,
                path,
                offset: 0,
                limit,
            },
            deadline,
            &mut pages,
        )?;
    }

    Ok(pages
        .into_iter()
        .enumerate()
        .map(|(matcher_index, page)| AstBatchMatch {
            matcher_index,
            page: page.expect("every matcher produces a SearchPage"),
        })
        .collect())
}

impl PreparedAstMatcher {
    /// Compiles a matcher for `language` and `pattern` without binding a single file path.
    pub fn new(language: &str, pattern: &str) -> Result<Self> {
        let profile = languages::require(language)?;
        let parser = profile.create_parser("__acdd_pattern__")?;
        Ok(Self {
            profile,
            pattern: pattern.to_owned(),
            parser,
            active_grammar: None,
            prepared_by_grammar: Vec::new(),
        })
    }

    /// Returns the mandatory literal identifier anchors required for `path`'s grammar.
    pub fn required_anchors(&mut self, path: &str) -> Result<Vec<String>> {
        let mut budget = SearchBudget::unbounded();
        let Some(variant) = self.prepare_variant(path, &mut budget)? else {
            return Ok(Vec::new());
        };
        Ok(variant.required_anchors.clone())
    }

    /// Searches one source file using the cached `PreparedPattern` and reused `Parser`.
    pub fn search_page(
        &mut self,
        source: &str,
        path: &str,
        offset: usize,
        limit: usize,
        deadline: std::time::Instant,
    ) -> Result<SearchPage> {
        anyhow::ensure!(
            limit > 0
                && offset
                    .checked_add(limit)
                    .is_some_and(|end| end <= SEARCH_MATCH_HORIZON),
            "AST search offset + limit must be 1..=10000; narrow path or pattern"
        );
        self.search_with_budget(source, path, offset, limit, SearchBudget::bounded(deadline))
    }

    fn prepare_variant(
        &mut self,
        path: &str,
        budget: &mut SearchBudget,
    ) -> Result<Option<&PreparedVariant>> {
        let grammar = self.profile.grammar(path);
        if self.active_grammar.as_ref() != Some(&grammar) {
            self.parser.set_language(&grammar)?;
            self.active_grammar = Some(grammar.clone());
        }
        if let Some(index) = self
            .prepared_by_grammar
            .iter()
            .position(|(cached, _)| *cached == grammar)
        {
            return Ok(Some(&self.prepared_by_grammar[index].1));
        }
        let Some(prepared) =
            prepare_search_pattern(&mut self.parser, self.profile, &self.pattern, budget)?
        else {
            return Ok(None);
        };
        let required_anchors = extract_required_anchors(
            prepared.node(self.profile),
            &prepared.source,
            prepared.mode == PatternMode::Declaration,
            prepared.declaration_prefix_end,
            self.profile,
        );
        self.prepared_by_grammar.push((
            grammar,
            PreparedVariant {
                prepared,
                required_anchors,
            },
        ));
        Ok(Some(
            &self
                .prepared_by_grammar
                .last()
                .expect("variant just pushed")
                .1,
        ))
    }

    fn search_with_budget(
        &mut self,
        source: &str,
        path: &str,
        offset: usize,
        limit: usize,
        mut budget: SearchBudget,
    ) -> Result<SearchPage> {
        let bounded = budget.deadline.is_some();
        if self.prepare_variant(path, &mut budget)?.is_none() {
            return Ok(SearchPage::limited());
        }
        let grammar = self.profile.grammar(path);
        let variant = &self
            .prepared_by_grammar
            .iter()
            .find(|(cached, _)| *cached == grammar)
            .expect("variant prepared above")
            .1;
        if !source_satisfies_anchors(self.profile, &variant.required_anchors, source) {
            return Ok(SearchPage::empty());
        }
        if !budget.prepare_parser(&mut self.parser) {
            return Ok(SearchPage::limited());
        }
        let tree = match self.parser.parse(source, None) {
            Some(tree) => tree,
            None if bounded => return Ok(SearchPage::limited()),
            None => bail!("parse cancelled"),
        };
        let target = TreeMatchTarget {
            source,
            path,
            offset,
            limit,
        };
        let mut walk = [TreeWalk::new(self.profile, variant, budget)?];
        walk_tree(&tree, &target, &mut walk);
        let [walk] = walk;
        Ok(walk.into_page())
    }
}

#[cfg(test)]
mod tests {
    use super::pattern_symbol_name;

    #[test]
    fn pattern_symbol_name_restricts_prefilter_to_indexed_declarations() {
        let mut cases: Vec<(&str, &str, Option<&str>)> = Vec::new();
        #[cfg(feature = "lang-rust")]
        {
            cases.push(("rust", "fn target_fn() {}", Some("target_fn")));
            cases.push((
                "rust",
                "struct TargetType { field: i32 }",
                Some("TargetType"),
            ));
            cases.push(("rust", "let x = $EXPR", None));
            cases.push(("rust", "x = $EXPR", None));
            cases.push(("rust", "x($ARGS)", None));
        }
        #[cfg(feature = "lang-python")]
        {
            cases.push(("python", "def target_fn():", Some("target_fn")));
            cases.push(("python", "class TargetClass:", Some("TargetClass")));
            cases.push(("python", "x = $EXPR", None));
            cases.push(("python", "x += $EXPR", None));
            cases.push(("python", "x($ARGS)", None));
        }
        #[cfg(feature = "lang-typescript")]
        {
            cases.push(("typescript", "function targetFn() {}", Some("targetFn")));
            cases.push(("typescript", "const x = $EXPR", None));
            cases.push(("typescript", "x = $EXPR", None));
        }
        for (lang, pattern, expected) in cases {
            let got = pattern_symbol_name(pattern, lang).unwrap();
            assert_eq!(got.as_deref(), expected, "lang={lang} pattern={pattern}");
        }
    }
}
