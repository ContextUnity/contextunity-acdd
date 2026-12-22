//! Structural AST extraction for the `syntax.special_case` rule: test-env reads, decision literals, and config values.

use crate::ast::search::{
    matchers_satisfy_anchors, search_matchers_in_tree, source_may_decode_literal,
    PreparedAstMatcher, SEARCH_MATCH_HORIZON,
};
use crate::ast::string_literal::decode_string_literal;
use crate::ast::syntax::text;
use crate::languages::profile::language_profile::{LanguageProfile, ProfileFlags};
use crate::languages::types::{last_any, CompiledSyntaxGrammar, SpecialCaseSpec, StringRole};
use anyhow::{ensure, Result};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tree_sitter::{Node as Syntax, Parser, Tree};

/// Parsed file bound to its language profile and `SpecialCaseSpec`.
struct Parsed<'a> {
    profile: &'static dyn LanguageProfile,
    syn: Arc<CompiledSyntaxGrammar>,
    spec: &'static SpecialCaseSpec,
    expr_wrappers: &'static [&'static str],
    src: &'a str,
    tree: Tree,
}

fn spec_for(path: &str) -> Option<(&'static dyn LanguageProfile, &'static SpecialCaseSpec)> {
    let profile = crate::languages::for_path(Path::new(path))?;
    let spec = profile.syntax_grammar_spec()?.special_case?;
    Some((profile, spec))
}

fn parse<'a>(path: &str, src: &'a str) -> Option<Parsed<'a>> {
    let (profile, spec) = spec_for(path)?;
    let gs = profile.syntax_grammar_spec()?;
    let lang = profile.grammar(path);
    let syn = gs.compile_cached(&lang).ok()?; // allow-discard: skip special-case scan when grammar fails
    let mut parser = Parser::new();
    parser.set_language(&lang).ok()?;
    let tree = parser.parse(src, None)?;
    Some(Parsed {
        profile,
        syn,
        spec,
        expr_wrappers: gs.expression_wrappers,
        src,
        tree,
    })
}

fn has_descendant(node: Syntax<'_>, target: usize) -> bool {
    if node.id() == target {
        return true;
    }
    let mut c = node.walk();
    let hit = node.children(&mut c).any(|ch| has_descendant(ch, target));
    hit
}

fn in_field(parent: Syntax<'_>, target: usize, field: Option<&str>) -> bool {
    let Some(name) = field else { return true };
    let mut c = parent.walk();
    let hit = parent
        .children_by_field_name(name, &mut c)
        .any(|ch| has_descendant(ch, target));
    hit
}

fn is_last_named(node: Syntax<'_>) -> bool {
    let mut next = node.next_named_sibling();
    while let Some(n) = next {
        if !n.is_extra() {
            return false;
        }
        next = n.next_named_sibling();
    }
    true
}

fn in_direct_field(parent: Syntax<'_>, target: usize, field: Option<&str>) -> bool {
    let Some(name) = field else { return true };
    let mut c = parent.walk();
    let hit = parent
        .children_by_field_name(name, &mut c)
        .any(|ch| ch.id() == target);
    hit
}

fn is_bare_wrapper(parent: Syntax<'_>, target: usize) -> bool {
    let mut c = parent.walk();
    parent
        .children(&mut c)
        .filter(|ch| !ch.is_extra())
        .last()
        .is_some_and(|ch| ch.id() == target)
}

fn is_decision_literal(node: Syntax<'_>, f: &Parsed<'_>) -> bool {
    let mut cur = node;
    while let Some(p) = cur.parent() {
        let kind = p.kind();
        if let Some((_, field, op_field)) =
            f.spec.decision_contexts.iter().find(|(k, _, _)| *k == kind)
        {
            if !in_direct_field(p, cur.id(), *field) {
                return false;
            }
            if let Some(op) = op_field {
                return p
                    .child_by_field_name(op)
                    .is_some_and(|o| f.spec.comparison_ops.contains(&text(o, f.src)));
            }
            return true;
        }
        if f.spec.value_wrappers.contains(&kind)
            || (!f.spec.tail_containers.is_empty()
                && f.expr_wrappers.contains(&kind)
                && is_bare_wrapper(p, cur.id()))
        {
            cur = p;
            continue;
        }
        if f.spec.tail_containers.contains(&kind) && is_last_named(cur) {
            if p.parent().is_some_and(|gp| {
                f.syn
                    .classify(gp.kind_id())
                    .is_some_and(|c| c.is_callable_scope())
            }) {
                return true;
            }
            cur = p;
            continue;
        }
        return false;
    }
    false
}

fn in_config_key(node: Syntax<'_>, spec: &SpecialCaseSpec) -> bool {
    let mut cur = node.parent();
    while let Some(p) = cur {
        if spec
            .config_key_fields
            .iter()
            .any(|(k, f)| *k == p.kind() && in_field(p, node.id(), *f))
        {
            return true;
        }
        cur = p.parent();
    }
    false
}

fn is_string_node(syn: &CompiledSyntaxGrammar, node: Syntax<'_>) -> bool {
    matches!(
        syn.string_role(node.kind_id()),
        Some(StringRole::Literal | StringRole::Concat)
    )
}

fn walk_literals(
    node: Syntax<'_>,
    f: &Parsed<'_>,
    keep: &impl Fn(Syntax<'_>) -> bool,
    out: &mut Vec<(usize, String)>,
) {
    if is_string_node(&f.syn, node) {
        if keep(node) {
            out.extend(
                decode_string_literal(&f.syn, node, f.src)
                    .map(|v| (node.start_position().row + 1, v)),
            );
        }
        return;
    }
    let mut c = node.walk();
    for ch in node.children(&mut c) {
        walk_literals(ch, f, keep, out);
    }
}

/// Decodes a matched env-read expression's captured `$KEY` (or bare member name when no `$KEY` exists).
fn captured_env_name(
    node: Syntax<'_>,
    syn: &CompiledSyntaxGrammar,
    spec: &SpecialCaseSpec,
    src: &str,
    key_text: Option<&str>,
) -> Option<String> {
    if let Some(raw_key) = key_text {
        let key_node = find_exact_node(node, src, raw_key)?;
        return if is_string_node(syn, key_node) {
            decode_string_literal(syn, key_node, src)
                .filter(|v| spec.test_env_names.contains(&v.as_str()))
        } else if key_node.child_count() == 0 {
            let raw = text(key_node, src);
            spec.test_env_names.contains(&raw).then(|| raw.to_owned())
        } else {
            None
        };
    }
    let tail = last_any(text(node, src));
    spec.test_env_names.contains(&tail).then(|| tail.to_owned())
}

fn find_exact_node<'t>(node: Syntax<'t>, src: &str, want: &str) -> Option<Syntax<'t>> {
    if text(node, src) == want {
        return Some(node);
    }
    let mut c = node.walk();
    let found = node
        .children(&mut c)
        .find_map(|ch| find_exact_node(ch, src, want));
    found
}

/// Cached per-profile `PreparedAstMatcher`s with their mandatory literal anchors.
#[derive(Default)]
pub(crate) struct EnvMatchers(HashMap<&'static str, Vec<(PreparedAstMatcher, Vec<String>)>>);

impl EnvMatchers {
    fn ensure_entries(
        &mut self,
        profile: &'static dyn LanguageProfile,
        spec: &'static SpecialCaseSpec,
        path: &str,
    ) -> &mut Vec<(PreparedAstMatcher, Vec<String>)> {
        self.0.entry(profile.id()).or_insert_with(|| {
            spec.env_read_patterns
                .iter()
                .filter_map(|p| {
                    let mut m = PreparedAstMatcher::new(profile.id(), p).ok()?; // allow-discard: skip invalid env-read pattern
                    let anchors = m.required_anchors(path).ok()?;
                    Some((m, anchors))
                })
                .collect()
        })
    }

    fn hits(&mut self, f: &Parsed<'_>, path: &str) -> Result<Vec<(usize, String)>> {
        if f.spec.env_read_patterns.is_empty() || f.spec.test_env_names.is_empty() {
            return Ok(Vec::new());
        }
        let entries = self.ensure_entries(f.profile, f.spec, path);
        let mut active: Vec<&mut PreparedAstMatcher> = entries
            .iter_mut()
            .filter(|(_, anchors)| matchers_satisfy_anchors(f.profile, anchors, f.src))
            .map(|(m, _)| m)
            .collect();
        if active.is_empty() {
            return Ok(Vec::new());
        }
        let pages = search_matchers_in_tree(
            &mut active,
            &f.tree,
            f.src,
            path,
            SEARCH_MATCH_HORIZON,
            Instant::now() + Duration::from_secs(2),
        )?;
        let mut out = Vec::new();
        for entry in pages {
            ensure!(
                entry.page.complete && !entry.page.work_limited,
                "incomplete special_case env-read evaluation for '{path}'"
            );
            for (found, m) in entry.page.ast_matches.iter().zip(entry.page.items.iter()) {
                let sp = &found.span;
                let Some(node) = f
                    .tree
                    .root_node()
                    .descendant_for_byte_range(sp.start, sp.end)
                else {
                    continue;
                };
                let key = m
                    .get("captures")
                    .and_then(|c| c.get("KEY"))
                    .and_then(|v| v.as_str());
                if let Some(name) = captured_env_name(node, &f.syn, f.spec, f.src, key) {
                    out.push((node.start_position().row + 1, name));
                }
            }
        }
        Ok(out)
    }
}

pub(crate) type Hits = Vec<(usize, String)>;

/// Scans one production file in at most one parse for env-read hits and candidate decision literals.
pub(crate) fn scan_production(
    matchers: &mut EnvMatchers,
    path: &str,
    src: &str,
    cand_literals: &[&str],
) -> Result<(Hits, Hits)> {
    let Some((profile, spec)) = spec_for(path) else {
        return Ok((Vec::new(), Vec::new()));
    };
    let want_env = !spec.env_read_patterns.is_empty()
        && source_may_decode_literal(profile, src, spec.test_env_names)
        && matchers
            .ensure_entries(profile, spec, path)
            .iter()
            .any(|(_, anchors)| matchers_satisfy_anchors(profile, anchors, src));
    let want_dec = source_may_decode_literal(profile, src, cand_literals);
    if !want_env && !want_dec {
        return Ok((Vec::new(), Vec::new()));
    }
    let Some(f) = parse(path, src) else {
        return Ok((Vec::new(), Vec::new()));
    };
    let env = if want_env {
        matchers.hits(&f, path)?
    } else {
        Vec::new()
    };
    let mut dec = Vec::new();
    if want_dec {
        walk_literals(
            f.tree.root_node(),
            &f,
            &|n| is_decision_literal(n, &f),
            &mut dec,
        );
    }
    Ok((env, dec))
}

fn collect_literals(
    path: &str,
    src: &str,
    needed: &[&str],
    require_config: bool,
    keep: impl Fn(&Parsed<'_>, Syntax<'_>) -> bool,
) -> HashSet<String> {
    let Some((profile, _)) = spec_for(path) else {
        return HashSet::new();
    };
    if (require_config && !profile.flags().has(ProfileFlags::CONFIG_DATA))
        || !source_may_decode_literal(profile, src, needed)
    {
        return HashSet::new();
    }
    let Some(f) = parse(path, src) else {
        return HashSet::new();
    };
    let mut out = Vec::new();
    walk_literals(f.tree.root_node(), &f, &|n| keep(&f, n), &mut out);
    out.into_iter()
        .map(|(_, v)| v)
        .filter(|v| needed.contains(&v.as_str()))
        .collect()
}

/// String literals matching `needed` outside `test_spans` in a production file (any string position).
pub(crate) fn production_literals(
    path: &str,
    src: &str,
    needed: &[&str],
    test_spans: &[(usize, usize)],
) -> HashSet<String> {
    collect_literals(path, src, needed, false, |_, n| {
        let line = n.start_position().row + 1;
        !test_spans.iter().any(|&(s, e)| (s..=e).contains(&line))
    })
}

/// String values (excluding mapping keys) from a `CONFIG_DATA` file matching `needed`.
pub(crate) fn config_values(path: &str, src: &str, needed: &[&str]) -> HashSet<String> {
    collect_literals(path, src, needed, true, |f, n| !in_config_key(n, f.spec))
}
