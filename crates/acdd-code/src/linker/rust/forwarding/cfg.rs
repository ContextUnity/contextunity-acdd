//! `#[cfg(...)]` predicates that separate mutually exclusive Rust sibling definitions.

use crate::models::{tags::LanguageId, Node};

/// Disambiguate Rust candidate sets whose definitions are pairwise mutually exclusive
/// under `#[cfg(...)]` attributes. Non-exclusive siblings remain ambiguous (fail-closed).
pub(in crate::linker::rust) fn disambiguate_rust_cfg_siblings(candidates: &mut Vec<&Node>) {
    if candidates.len() <= 1
        || !candidates
            .iter()
            .all(|node| node.language == LanguageId::Rust)
    {
        return;
    }
    let Some(mut parsed) = (candidates.iter())
        .map(|node| Some((*node, node_cfg_expr(node)?)))
        .collect::<Option<Vec<_>>>()
    else {
        return;
    };
    // A provably disabled declaration never wins over an enabled sibling.
    parsed.retain(|(_, expr)| eval_cfg(expr) != CfgTruth::False);
    for i in 0..parsed.len() {
        for j in (i + 1)..parsed.len() {
            if !cfg_mutually_exclusive(&parsed[i].1, &parsed[j].1) {
                return;
            }
        }
    }
    let Some(&(chosen, _)) = parsed.iter().min_by(|(a, a_expr), (b, b_expr)| {
        let a_neg = matches!(a_expr, CfgExpr::Not(_));
        let b_neg = matches!(b_expr, CfgExpr::Not(_));
        a_neg.cmp(&b_neg).then_with(|| a.id.cmp(&b.id))
    }) else {
        return;
    };
    candidates.clear();
    candidates.push(chosen);
}

/// Whether a Rust declaration can exist given its persisted attributes: lint, doc, and `path`
/// attributes keep it, every `cfg` predicate must parse and be satisfiable (`cfg(any())` never
/// holds), and a `cfg_attr` or attribute macro may remove or move it.
pub(super) fn may_exist(node: &Node) -> bool {
    let decorators = node.detail_entry(crate::models::details::NodeDetailKey::DECORATORS);
    let raw = decorators.as_array().into_iter().flatten();
    raw.filter_map(|value| value.as_str()).all(|raw| {
        let inner = raw
            .trim()
            .strip_prefix("#[")
            .unwrap_or_default()
            .trim_start();
        let name = inner
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .next();
        match name.unwrap_or_default() {
            "allow" | "warn" | "deny" | "forbid" | "expect" | "doc" | "path" => true,
            "cfg" => {
                parse_cfg_attribute(raw).is_some_and(|expr| eval_cfg(&expr) != CfgTruth::False)
            }
            _ => false,
        }
    })
}

/// Kleene truth of a `cfg` predicate whose options other than `true`/`false` are unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CfgTruth {
    True,
    False,
    Unknown,
}

fn eval_cfg(expr: &CfgExpr) -> CfgTruth {
    // `all` is absorbed by `False` (empty: `True`), `any` by `True` (empty: `False`).
    let fold = |items: &[CfgExpr], absorbing: CfgTruth, empty: CfgTruth| {
        items
            .iter()
            .map(eval_cfg)
            .fold(empty, |acc, truth| match (acc, truth) {
                _ if acc == absorbing || truth == absorbing => absorbing,
                (_, CfgTruth::Unknown) | (CfgTruth::Unknown, _) => CfgTruth::Unknown,
                _ => acc,
            })
    };
    match expr {
        CfgExpr::All(items) => fold(items, CfgTruth::False, CfgTruth::True),
        CfgExpr::Any(items) => fold(items, CfgTruth::True, CfgTruth::False),
        CfgExpr::Not(inner) => match eval_cfg(inner) {
            CfgTruth::True => CfgTruth::False,
            CfgTruth::False => CfgTruth::True,
            CfgTruth::Unknown => CfgTruth::Unknown,
        },
        CfgExpr::Atom(atom) if atom == "true" => CfgTruth::True,
        CfgExpr::Atom(atom) if atom == "false" => CfgTruth::False,
        CfgExpr::Atom(_) | CfgExpr::KeyValue(..) => CfgTruth::Unknown,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CfgExpr {
    Atom(String),
    KeyValue(String, String),
    Not(Box<CfgExpr>),
    All(Vec<CfgExpr>),
    Any(Vec<CfgExpr>),
}

fn node_cfg_expr(node: &Node) -> Option<CfgExpr> {
    let decorators = node
        .detail_entry(crate::models::details::NodeDetailKey::DECORATORS)
        .as_array()?;
    let mut clauses = Vec::new();
    for raw in decorators.iter().filter_map(|value| value.as_str()) {
        if let Some(expr) = parse_cfg_attribute(raw) {
            clauses.push(expr);
        }
    }
    match clauses.len() {
        0 => None,
        1 => clauses.pop(),
        _ => Some(CfgExpr::All(clauses)),
    }
}

fn parse_cfg_attribute(raw: &str) -> Option<CfgExpr> {
    let trimmed = raw.trim();
    let inner = trimmed.strip_prefix("#[")?.strip_suffix(']')?.trim();
    let body = inner.strip_prefix("cfg")?.trim();
    let body = body.strip_prefix('(')?.strip_suffix(')')?.trim();
    parse_cfg_expr(body)
}

fn strip_cfg_call<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    s.strip_prefix(name)?
        .trim_start()
        .strip_prefix('(')?
        .strip_suffix(')')
}

fn parse_cfg_expr(input: &str) -> Option<CfgExpr> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(inner) = strip_cfg_call(s, "not") {
        return Some(CfgExpr::Not(Box::new(parse_cfg_expr(inner)?)));
    }
    for (prefix, is_all) in [("all", true), ("any", false)] {
        let Some(inner) = strip_cfg_call(s, prefix) else {
            continue;
        };
        let items = split_cfg_args(inner)
            .into_iter()
            .map(parse_cfg_expr)
            .collect::<Option<Vec<_>>>()?;
        return Some(if is_all {
            CfgExpr::All(items)
        } else {
            CfgExpr::Any(items)
        });
    }
    if let Some((key, value)) = s.split_once('=') {
        let key = key.trim();
        let value = value.trim().trim_matches('"');
        return (!key.is_empty() && !value.is_empty())
            .then(|| CfgExpr::KeyValue(key.to_owned(), value.to_owned()));
    }
    if s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Some(match s {
            "unix" => CfgExpr::KeyValue("target_family".to_owned(), "unix".to_owned()),
            "windows" => CfgExpr::KeyValue("target_family".to_owned(), "windows".to_owned()),
            _ => CfgExpr::Atom(s.to_owned()),
        });
    }
    None
}

fn split_cfg_args(input: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    crate::languages::types::split_top_level_delimited(
        input,
        crate::languages::types::DelimitedSplitOptions {
            delimiter: ',',
            track_angles: false,
            track_brackets: false,
            track_quotes: true,
            strict: false,
        },
        |item, _| {
            if !item.is_empty() {
                parts.push(item);
            }
            Ok(())
        },
    )
    .expect("a lenient split with an infallible callback cannot fail");
    parts
}

fn cfg_mutually_exclusive(a: &CfgExpr, b: &CfgExpr) -> bool {
    match (a, b) {
        (CfgExpr::All(xs), other) | (other, CfgExpr::All(xs)) => {
            xs.iter().any(|x| cfg_mutually_exclusive(x, other))
        }
        (CfgExpr::Any(xs), other) | (other, CfgExpr::Any(xs)) => {
            !xs.is_empty() && xs.iter().all(|x| cfg_mutually_exclusive(x, other))
        }
        (CfgExpr::Not(inner), other) | (other, CfgExpr::Not(inner)) => cfg_implies(other, inner),
        (CfgExpr::KeyValue(k1, v1), CfgExpr::KeyValue(k2, v2)) => {
            if k1 == k2 && v1 != v2 {
                return matches!(
                    k1.as_str(),
                    "target_os"
                        | "target_arch"
                        | "target_endian"
                        | "target_env"
                        | "target_pointer_width"
                        | "target_vendor"
                        | "target_abi"
                        | "target_family"
                );
            }
            os_family_conflict(k1, v1, k2, v2) || os_family_conflict(k2, v2, k1, v1)
        }
        _ => false,
    }
}

fn cfg_implies(premise: &CfgExpr, conclusion: &CfgExpr) -> bool {
    if premise == conclusion {
        return true;
    }
    match conclusion {
        CfgExpr::Any(xs) => xs.iter().any(|x| cfg_implies(premise, x)),
        CfgExpr::All(xs) => !xs.is_empty() && xs.iter().all(|x| cfg_implies(premise, x)),
        _ => false,
    }
}

fn os_family_conflict(k_os: &str, v_os: &str, k_fam: &str, v_fam: &str) -> bool {
    if k_os != "target_os" || k_fam != "target_family" {
        return false;
    }
    let os_is_unix = matches!(
        v_os,
        "linux"
            | "macos"
            | "freebsd"
            | "netbsd"
            | "openbsd"
            | "dragonfly"
            | "ios"
            | "android"
            | "solaris"
            | "illumos"
    );
    (os_is_unix && v_fam == "windows") || (v_os == "windows" && v_fam == "unix")
}
