//! `macro_rules!` arm selection and bounded transcription over token trees: invocations match the
//! first arm whose pattern consumes all tokens, and item-free arms forward through nested invocations.

use super::templates::{is_plain_ident, MacroArmBody, MacroItem, MacroTemplate, MAX_MACRO_ITEMS};
use super::tokens::{Frag, Tok, MAX_TOKEN_DEPTH};
use std::collections::{HashMap, HashSet};

/// Nested invocation depth past which expansion fails closed (recursive TT munchers terminate here).
const MAX_EXPANSION_DEPTH: usize = 16;
/// Tokens one invocation's expansion tree may match and transcribe before it fails closed.
const MAX_EXPANSION_WORK: usize = 1 << 16;

#[derive(Clone)]
enum Capture {
    One(Vec<Tok>),
    Many(Vec<Capture>),
}

type Captures = HashMap<String, Capture>;
/// Metavariable names in first-use order, with indexed membership.
type Names<'a> = (Vec<&'a str>, HashSet<&'a str>);

/// Work budget shared by one invocation's whole expansion tree. Every matcher and transcriber path
/// charges it before doing the work; exhaustion, or token nesting past [`MAX_TOKEN_DEPTH`], zeroes it
/// so callers can tell a fail-closed abort from an arm mismatch.
struct Budget {
    remaining: usize,
}

impl Budget {
    fn step(&mut self, cost: usize) -> Option<()> {
        let left = self.remaining.checked_sub(cost);
        self.remaining = left.unwrap_or(0);
        left.map(drop)
    }

    fn exhausted(&self) -> bool {
        self.remaining == 0
    }

    /// Admits a token list at nesting `depth`, aborting the expansion past [`MAX_TOKEN_DEPTH`].
    fn enter(&mut self, depth: usize) -> Option<()> {
        let cost = if depth > MAX_TOKEN_DEPTH {
            usize::MAX
        } else {
            0
        };
        self.step(cost)
    }

    /// Charges every token of `toks` at nesting `depth`, descending incrementally into groups and
    /// collecting the metavariables they mention into `vars` in first-use order.
    fn charge<'a>(&mut self, toks: &'a [Tok], depth: usize, vars: &mut Names<'a>) -> Option<()> {
        self.enter(depth)?;
        for tok in toks {
            self.step(1)?;
            match tok {
                Tok::Var(name) | Tok::Bind(name, _) => {
                    if vars.1.insert(name) {
                        vars.0.push(name);
                    }
                }
                Tok::Group(_, inner) | Tok::Rep(inner, ..) => {
                    self.charge(inner, depth + 1, vars)?
                }
                _ => {}
            }
        }
        Some(())
    }
}

fn is_literal(tok: &str) -> bool {
    tok.starts_with(|ch: char| ch.is_ascii_digit() || ch == '"' || ch == '\'')
        || ["b\"", "b'", "r\"", "r#", "br"]
            .iter()
            .any(|prefix| tok.starts_with(prefix))
        || matches!(tok, "true" | "false")
}

impl Frag {
    /// Tokens this fragment consumes from `toks`, stopping before `next` (the following pattern);
    /// each scanned token is charged before it is inspected.
    fn span(self, toks: &[Tok], next: Option<&Tok>, budget: &mut Budget) -> Option<usize> {
        let leaf = |index: usize| match toks.get(index) {
            Some(Tok::Leaf(tok)) => tok.as_str(),
            _ => "",
        };
        match self {
            Self::Vis if leaf(0) == "pub" => {
                Some(1 + usize::from(matches!(toks.get(1), Some(Tok::Group('(', _)))))
            }
            Self::Vis => Some(0),
            Self::Tt => toks.first().map(|_| 1),
            Self::Ident => is_plain_ident(leaf(0)).then_some(1),
            Self::Lifetime => (leaf(0) == "'" && is_plain_ident(leaf(1))).then_some(2),
            Self::Literal if leaf(0) == "-" => is_literal(leaf(1)).then_some(2),
            Self::Literal => is_literal(leaf(0)).then_some(1),
            Self::Type | Self::Seq => {
                let (mut depth, mut len) = (0usize, 0);
                for tok in toks {
                    budget.step(1)?;
                    if depth == 0
                        && (matches!(tok, Tok::Leaf(t) if matches!(t.as_str(), "," | ";" | "=>"))
                            || next.is_some_and(|next| starts(next, tok)))
                    {
                        break;
                    }
                    if let (Self::Type, Tok::Leaf(t)) = (self, tok) {
                        match t.as_str() {
                            "<" => depth += 1,
                            ">" => depth = depth.saturating_sub(1),
                            ">>" => depth = depth.saturating_sub(2),
                            _ => {}
                        }
                    }
                    len += 1;
                }
                (len > 0).then_some(len)
            }
        }
    }
}

/// Whether `tok` can start a match of the literal or group pattern `pattern`.
fn starts(pattern: &Tok, tok: &Tok) -> bool {
    match (pattern, tok) {
        (Tok::Leaf(_), _) => pattern == tok,
        (Tok::Group(left, _), Tok::Group(right, _)) => left == right,
        _ => false,
    }
}

/// Matches a prefix of `toks` (nested `depth` deep) against `pats`, returning the consumed count.
fn match_seq(
    pats: &[Tok],
    toks: &[Tok],
    env: &mut Captures,
    budget: &mut Budget,
    depth: usize,
) -> Option<usize> {
    budget.enter(depth)?;
    let mut pos = 0;
    for (index, pat) in pats.iter().enumerate() {
        budget.step(1)?;
        let rest = &toks[pos..];
        pos += match pat {
            Tok::Bind(name, frag) => {
                let len = frag.span(rest, pats.get(index + 1), budget)?;
                budget.charge(&rest[..len], depth, &mut Names::default())?;
                env.insert(name.clone(), Capture::One(rest[..len].to_vec()));
                len
            }
            Tok::Rep(inner, sep, op) => {
                match_rep(inner, (sep.as_deref(), *op), rest, env, budget, depth + 1)?
            }
            Tok::Group(delim, inner) => match rest.first()? {
                Tok::Group(found, body)
                    if found == delim
                        && match_seq(inner, body, env, budget, depth + 1)? == body.len() =>
                {
                    1
                }
                _ => return None,
            },
            literal => (rest.first()? == literal).then_some(1)?,
        };
    }
    Some(pos)
}

fn match_rep(
    inner: &[Tok],
    (sep, op): (Option<&str>, char),
    toks: &[Tok],
    env: &mut Captures,
    budget: &mut Budget,
    depth: usize,
) -> Option<usize> {
    let mut iterations: Vec<Captures> = Vec::new();
    let mut pos = 0;
    while op != '?' || iterations.is_empty() {
        budget.step(1)?;
        let separated = !iterations.is_empty() && sep.is_some();
        if separated && toks.get(pos) != sep.map(|sep| Tok::Leaf(sep.to_owned())).as_ref() {
            break;
        }
        let start = pos + usize::from(separated);
        let mut scoped = Captures::new();
        match match_seq(inner, &toks[start..], &mut scoped, budget, depth) {
            Some(len) if len > 0 => pos = start + len,
            _ if budget.exhausted() => return None,
            _ => break,
        }
        iterations.push(scoped);
    }
    if op == '+' && iterations.is_empty() {
        return None;
    }
    let mut names = Names::default();
    budget.charge(inner, depth, &mut names)?;
    budget.step(names.0.len().saturating_mul(iterations.len().max(1)))?;
    for name in names.0 {
        let captures = iterations
            .iter_mut()
            .map(|scoped| scoped.remove(name).unwrap_or(Capture::Many(Vec::new())));
        let captures = Capture::Many(captures.collect());
        env.insert(name.to_owned(), captures);
    }
    Some(pos)
}

/// Metavariable bindings visible to a transcription.
type Env<'e> = dyn Fn(&str) -> Option<&'e Capture> + 'e;

/// Transcribes `toks` nested `depth` deep in the output; spliced captures are charged and
/// depth-checked before they are cloned, so composed groups never exceed [`MAX_TOKEN_DEPTH`].
fn transcribe(
    toks: &[Tok],
    env: &Env<'_>,
    out: &mut Vec<Tok>,
    budget: &mut Budget,
    depth: usize,
) -> Option<()> {
    budget.enter(depth)?;
    for tok in toks {
        budget.step(1)?;
        match tok {
            Tok::Var(name) => match env(name) {
                Some(Capture::One(value)) => {
                    budget.charge(value, depth, &mut Names::default())?;
                    out.extend(value.iter().cloned());
                }
                Some(Capture::Many(_)) => return None,
                None => out.push(tok.clone()),
            },
            Tok::Group(delim, inner) => {
                let mut body = Vec::new();
                transcribe(inner, env, &mut body, budget, depth + 1)?;
                out.push(Tok::Group(*delim, body));
            }
            Tok::Rep(inner, sep, _) => {
                transcribe_repetition(inner, sep.as_deref(), env, out, (budget, depth + 1))?;
            }
            _ => out.push(tok.clone()),
        }
    }
    Some(())
}

/// Transcribes `$( … ) sep op` once per capture of its repeated metavariables (none shorter).
fn transcribe_repetition(
    inner: &[Tok],
    sep: Option<&str>,
    env: &Env<'_>,
    out: &mut Vec<Tok>,
    (budget, depth): (&mut Budget, usize),
) -> Option<()> {
    let mut names = Names::default();
    budget.charge(inner, depth, &mut names)?;
    let mut counts = names.0.iter().filter_map(|name| match env(name)? {
        Capture::Many(captures) => Some(captures.len()),
        Capture::One(_) => None,
    });
    let count = counts.next()?;
    counts.all(|len| len >= count).then_some(())?;
    for index in 0..count {
        budget.step(1)?;
        let scoped = |name: &str| match env(name)? {
            Capture::Many(captures) => captures.get(index),
            one => Some(one),
        };
        if let Some(sep) = sep.filter(|_| index > 0) {
            out.push(Tok::Leaf(sep.to_owned()));
        }
        transcribe(inner, &scoped, out, budget, depth)?;
    }
    Some(())
}

fn single_ident(binding: Option<&Capture>) -> Option<String> {
    match binding? {
        Capture::One(toks) => match toks.as_slice() {
            [Tok::Leaf(tok)] if is_plain_ident(tok) => Some(tok.clone()),
            _ => None,
        },
        Capture::Many(_) => None,
    }
}

/// Distinct identifiers of a (repeated) capture in first-use order; each capture is charged before
/// it is inspected, and more than [`MAX_MACRO_ITEMS`] names abort the expansion instead of truncating.
fn collect_idents<'c>(
    binding: &'c Capture,
    budget: &mut Budget,
    out: &mut Vec<String>,
    seen: &mut HashSet<&'c str>,
) -> Option<()> {
    budget.step(1)?;
    match binding {
        Capture::Many(captures) => captures
            .iter()
            .try_for_each(|capture| collect_idents(capture, budget, out, seen)),
        Capture::One(toks) => match toks.as_slice() {
            [Tok::Leaf(tok)] if is_plain_ident(tok) && seen.insert(tok) => {
                (out.len() < MAX_MACRO_ITEMS).then(|| out.push(tok.clone()))
            }
            _ => Some(()),
        },
    }
}

/// An item one expansion step generates, with its invocation-bound name and variants.
pub(super) struct Expanded<'t> {
    pub(super) item: &'t MacroItem,
    pub(super) name: String,
    pub(super) public: bool,
    pub(super) variants: Vec<String>,
}

/// Expands `args` through `template` under a fresh depth and work budget. Returns `None` when an arm
/// fails to match, transcription diverges, or a work or variant limit is hit (no partial
/// projection), else whether every selected arm is representable and every nested macro resolved.
pub(super) fn expand<'t>(
    template: &'t MacroTemplate,
    args: &[Tok],
    lookup: &dyn Fn(&str) -> Option<&'t MacroTemplate>,
    out: &mut Vec<Expanded<'t>>,
) -> Option<bool> {
    let mut budget = Budget {
        remaining: MAX_EXPANSION_WORK,
    };
    expand_step(template, args, lookup, (0, &mut budget), out)
}

/// One expansion step at nesting `depth`; arm matching and transcription charge the shared budget
/// so branching recursion cannot fan out past it. An unsupported arm stops the step before its
/// nested calls run, so it never contributes a partial projection.
fn expand_step<'t>(
    template: &'t MacroTemplate,
    args: &[Tok],
    lookup: &dyn Fn(&str) -> Option<&'t MacroTemplate>,
    (depth, budget): (usize, &mut Budget),
    out: &mut Vec<Expanded<'t>>,
) -> Option<bool> {
    if depth > MAX_EXPANSION_DEPTH {
        return None;
    }
    let (rule, env) = template.rules.iter().find_map(|rule| {
        budget.step(1)?;
        let mut env = Captures::new();
        (match_seq(&rule.pattern, args, &mut env, budget, 0)? == args.len()).then_some((rule, env))
    })?;
    let item = match &rule.body {
        MacroArmBody::Unsupported => return Some(false),
        MacroArmBody::Item(item) => Some(item),
        MacroArmBody::Forward => None,
    };
    let public = rule.vis_param.as_ref().and_then(|vis| env.get(vis)).is_some_and(
        |binding| matches!(binding, Capture::One(toks) if toks == &[Tok::Leaf("pub".to_owned())]),
    );
    if let Some(item) = item {
        let name = match item.name.strip_prefix('$') {
            Some(var) => single_ident(env.get(var))?,
            None => item.name.clone(),
        };
        let mut variants = Vec::new();
        if let Some(binding) = item.variant_var.as_ref().and_then(|var| env.get(var)) {
            collect_idents(binding, budget, &mut variants, &mut HashSet::new())?;
        }
        out.push(Expanded {
            item,
            name,
            public,
            variants,
        });
    }
    let mut complete = true;
    for (path, call_args) in &rule.calls {
        let mut transcribed = Vec::new();
        transcribe(
            call_args,
            &|name| env.get(name),
            &mut transcribed,
            budget,
            0,
        )?;
        let nested = if *path == template.name {
            Some(template)
        } else {
            lookup(path)
        };
        match nested {
            Some(nested) => {
                complete &=
                    expand_step(nested, &transcribed, lookup, (depth + 1, &mut *budget), out)?;
            }
            None => complete = false,
        }
    }
    Some(complete)
}
