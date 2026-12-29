//! Boolean `when:` expression parser, normalizer, and evaluator over tags and typed namespaces.

use acdd_core::contracts::swarm::NamespaceRoot;
use acdd_core::errors::{AcddError, ErrorCode};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

/// Read-only typed view over serialized `spec.*` metadata for `when:` evaluation.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SpecWhenView<'a>(pub(crate) &'a Value);

/// Read-only typed view over serialized `diff.*` metadata for `when:` evaluation.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DiffWhenView<'a>(pub(crate) &'a Value);

/// Read-only typed view over serialized `input.*`, `item.*`, or `event.*` payloads for `when:` evaluation.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WhenPayloadView<'a>(pub(crate) &'a Value);

/// Read-only typed map of `<gate_id>.*` output payloads for `when:` evaluation.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GateStatusMap<'a>(pub(crate) &'a BTreeMap<String, Value>);

/// Evaluation context for extended `when:` predicates (`tags`, `spec.*`, `input.*`, `<gate_id>.*`, `item.*`, `event.*`, `diff.*`).
#[derive(Debug, Clone, Default)]
pub(crate) struct WhenEvalContext<'a> {
    pub tags: &'a [String],
    pub spec: Option<SpecWhenView<'a>>,
    pub input: Option<WhenPayloadView<'a>>,
    pub item: Option<WhenPayloadView<'a>>,
    pub event: Option<WhenPayloadView<'a>>,
    pub diff: Option<DiffWhenView<'a>>,
    pub gates: Option<GateStatusMap<'a>>,
}

/// Parsed boolean predicate expression over tags and namespaced paths (`!`, `&`/`+`, `|`, parentheses).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum WhenExpr {
    /// Bare tag match (`tag`).
    Tag(String),
    /// Namespaced reference (`spec.tasks`, `input.channels`, `item.is_new`, `<gate_id>.items`).
    Ref {
        root: NamespaceRoot,
        path: Vec<String>,
    },
    /// Logical negation (`!expr`).
    Not(Box<WhenExpr>),
    /// Logical conjunction (`left & right` or `left + right`).
    And(Box<WhenExpr>, Box<WhenExpr>),
    /// Logical disjunction (`left | right`).
    Or(Box<WhenExpr>, Box<WhenExpr>),
}

impl WhenExpr {
    /// Parse a boolean `when:` expression string.
    pub fn parse(raw: &str) -> Result<Self, AcddError> {
        let tokens = tokenize(raw)?;
        if tokens.is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "when expression cannot be empty",
            ));
        }
        let mut parser = Parser {
            tokens: &tokens,
            pos: 0,
        };
        let expr = parser.parse_or()?;
        if parser.pos < parser.tokens.len() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("unexpected trailing token in when expression '{raw}'"),
            ));
        }
        Ok(expr)
    }

    /// Evaluate this predicate against a full namespace evaluation context.
    pub fn eval_with(&self, ctx: &WhenEvalContext<'_>) -> bool {
        match self {
            Self::Tag(tag) => ctx.tags.iter().any(|item| item == tag),
            Self::Ref { root, path } => match root {
                NamespaceRoot::Tags => {
                    path.len() == 1 && ctx.tags.iter().any(|item| item == &path[0])
                }
                NamespaceRoot::Spec => {
                    resolve_json_path(ctx.spec.map(|v| v.0), path).is_some_and(value_is_truthy)
                }
                NamespaceRoot::Input => {
                    resolve_json_path(ctx.input.map(|v| v.0), path).is_some_and(value_is_truthy)
                }
                NamespaceRoot::Item => {
                    resolve_json_path(ctx.item.map(|v| v.0), path).is_some_and(value_is_truthy)
                }
                NamespaceRoot::Event => {
                    resolve_json_path(ctx.event.map(|v| v.0), path).is_some_and(value_is_truthy)
                }
                NamespaceRoot::Diff => {
                    resolve_json_path(ctx.diff.map(|v| v.0), path).is_some_and(value_is_truthy)
                }
                NamespaceRoot::Gate(id) => {
                    resolve_json_path(ctx.gates.and_then(|g| g.0.get(id)), path)
                        .is_some_and(value_is_truthy)
                }
            },
            Self::Not(inner) => !inner.eval_with(ctx),
            Self::And(left, right) => left.eval_with(ctx) && right.eval_with(ctx),
            Self::Or(left, right) => left.eval_with(ctx) || right.eval_with(ctx),
        }
    }

    fn references_root_pred(&self, pred: &impl Fn(&NamespaceRoot) -> bool) -> bool {
        match self {
            Self::Tag(_) => false,
            Self::Ref { root, .. } => pred(root),
            Self::Not(inner) => inner.references_root_pred(pred),
            Self::And(left, right) | Self::Or(left, right) => {
                left.references_root_pred(pred) || right.references_root_pred(pred)
            }
        }
    }

    /// Return `true` when this predicate references any `item.*` field.
    pub fn references_item(&self) -> bool {
        self.references_root_pred(&|root| *root == NamespaceRoot::Item)
    }

    /// Return `true` when this predicate references any `diff.*` field.
    pub(crate) fn references_diff(&self) -> bool {
        self.references_root_pred(&|root| *root == NamespaceRoot::Diff)
    }

    /// Return `true` when this predicate references any dynamic runtime namespace (`diff.*` or `<gate>.*`).
    pub(crate) fn references_dynamic_runtime(&self) -> bool {
        self.references_root_pred(&|root| {
            matches!(root, NamespaceRoot::Diff | NamespaceRoot::Gate(_))
        })
    }

    /// Return `true` when this predicate references dynamic `item.*`, `event.*`, `diff.*`, or `<gate>.*`.
    pub(crate) fn references_dynamic_when(&self) -> bool {
        self.references_root_pred(&|root| {
            matches!(
                root,
                NamespaceRoot::Item
                    | NamespaceRoot::Event
                    | NamespaceRoot::Diff
                    | NamespaceRoot::Gate(_)
            )
        })
    }

    /// Return `true` when this predicate references any runtime-only namespace (`diff.*`, `<gate>.*`, `input.*`, `event.*`).
    pub(crate) fn references_runtime_namespace(&self) -> bool {
        self.references_root_pred(&|root| {
            matches!(
                root,
                NamespaceRoot::Diff
                    | NamespaceRoot::Gate(_)
                    | NamespaceRoot::Input
                    | NamespaceRoot::Event
            )
        })
    }

    /// Collect every bare tag identifier referenced in this expression.
    pub fn referenced_tags(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        self.collect_tags(&mut out);
        out
    }

    fn collect_tags(&self, out: &mut BTreeSet<String>) {
        match self {
            Self::Tag(tag) => {
                out.insert(tag.clone());
            }
            Self::Ref {
                root: NamespaceRoot::Tags,
                path,
            } if path.len() == 1 => {
                out.insert(path[0].clone());
            }
            Self::Ref { .. } => {}
            Self::Not(inner) => inner.collect_tags(out),
            Self::And(left, right) | Self::Or(left, right) => {
                left.collect_tags(out);
                right.collect_tags(out);
            }
        }
    }

    /// Validate all tag and namespace references against `allowed_tags` and `known_gates`.
    pub fn validate_with_gates(
        &self,
        allowed_tags: &BTreeSet<String>,
        known_gates: &BTreeSet<String>,
        context: &str,
    ) -> Result<(), AcddError> {
        match self {
            Self::Tag(tag) => {
                if tag != "default" && !allowed_tags.contains(tag) {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!("{context}: unknown tag '{tag}' in when expression"),
                    ));
                }
            }
            Self::Ref { root, path } => match root {
                NamespaceRoot::Tags => {
                    if path.len() != 1 || (path[0] != "default" && !allowed_tags.contains(&path[0]))
                    {
                        return Err(AcddError::new(
                            ErrorCode::WorkflowSchemaInvalid,
                            format!(
                                "{context}: unknown tag reference 'tags.{}' in when expression",
                                path.join(".")
                            ),
                        ));
                    }
                }
                NamespaceRoot::Spec
                | NamespaceRoot::Input
                | NamespaceRoot::Item
                | NamespaceRoot::Event
                | NamespaceRoot::Diff => {}
                NamespaceRoot::Gate(id) => {
                    if !known_gates.contains(id) {
                        return Err(AcddError::new(
                            ErrorCode::WorkflowSchemaInvalid,
                            format!(
                                "{context}: unknown namespace or gate '{id}' in when expression"
                            ),
                        ));
                    }
                }
            },
            Self::Not(inner) => inner.validate_with_gates(allowed_tags, known_gates, context)?,
            Self::And(left, right) | Self::Or(left, right) => {
                left.validate_with_gates(allowed_tags, known_gates, context)?;
                right.validate_with_gates(allowed_tags, known_gates, context)?;
            }
        }
        Ok(())
    }
}

/// Traverse a nested JSON object/array path.
pub(crate) fn resolve_json_path<'a>(root: Option<&'a Value>, path: &[String]) -> Option<&'a Value> {
    let mut cur = root?;
    for seg in path {
        cur = match cur {
            Value::Object(map) => map.get(seg)?,
            Value::Array(arr) => arr.get(seg.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(cur)
}

fn value_is_truthy(val: &Value) -> bool {
    match val {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

impl fmt::Display for WhenExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tag(tag) => f.write_str(tag),
            Self::Ref { root, path } => write!(f, "{}.{}", root.as_str(), path.join(".")),
            Self::Not(inner) => match inner.as_ref() {
                Self::Tag(_) | Self::Ref { .. } | Self::Not(_) => write!(f, "!{inner}"),
                Self::And(_, _) | Self::Or(_, _) => write!(f, "!({inner})"),
            },
            Self::And(left, right) => {
                write_and_operand(left, f)?;
                f.write_str(" & ")?;
                write_and_operand(right, f)
            }
            Self::Or(left, right) => write!(f, "{left} | {right}"),
        }
    }
}

fn write_and_operand(expr: &WhenExpr, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match expr {
        WhenExpr::Or(_, _) => write!(f, "({expr})"),
        _ => write!(f, "{expr}"),
    }
}

/// Normalize an optional `when:` expression string for canonical workflow comparison.
pub(crate) fn normalize_optional_when(raw: Option<&str>) -> Result<Option<String>, AcddError> {
    match raw {
        None => Ok(None),
        Some(text) => Ok(Some(WhenExpr::parse(text)?.to_string())),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Ident(String),
    Bang,
    And,
    Or,
    LParen,
    RParen,
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphanumeric()
}

fn is_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.'
}

fn lex_when_ident(raw: &str, bytes: &[u8], i: &mut usize) -> Result<Token, AcddError> {
    let start = *i;
    *i += 1;
    while *i < bytes.len() && is_ident_cont(bytes[*i]) {
        *i += 1;
    }
    let ident = &raw[start..*i];
    if ident.len() > 128 {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("identifier '{ident}' in when expression exceeds 128 characters"),
        ));
    }
    if ident.ends_with('.') || ident.contains("..") {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("malformed dotted reference '{ident}' in when expression '{raw}'"),
        ));
    }
    Ok(Token::Ident(ident.to_owned()))
}

fn tokenize(raw: &str) -> Result<Vec<Token>, AcddError> {
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    let mut tokens = Vec::new();
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        match b {
            b'!' => {
                tokens.push(Token::Bang);
                i += 1;
            }
            b'+' => {
                tokens.push(Token::And);
                i += 1;
            }
            b'&' => {
                i += 1 + usize::from(bytes.get(i + 1) == Some(&b'&'));
                tokens.push(Token::And);
            }
            b'|' => {
                i += 1 + usize::from(bytes.get(i + 1) == Some(&b'|'));
                tokens.push(Token::Or);
            }
            b'(' => {
                tokens.push(Token::LParen);
                i += 1;
            }
            b')' => {
                tokens.push(Token::RParen);
                i += 1;
            }
            _ if is_ident_start(b) => tokens.push(lex_when_ident(raw, bytes, &mut i)?),
            _ => {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "invalid character '{}' in when expression '{raw}'",
                        raw[i..].chars().next().unwrap_or('?')
                    ),
                ));
            }
        }
    }
    Ok(tokens)
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        let tok = self.tokens.get(self.pos).cloned();
        if tok.is_some() {
            self.pos += 1;
        }
        tok
    }

    fn parse_or(&mut self) -> Result<WhenExpr, AcddError> {
        let mut left = self.parse_and()?;
        while matches!(self.peek(), Some(Token::Or)) {
            self.next();
            let right = self.parse_and()?;
            left = WhenExpr::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<WhenExpr, AcddError> {
        let mut left = self.parse_not()?;
        while matches!(self.peek(), Some(Token::And)) {
            self.next();
            let right = self.parse_not()?;
            left = WhenExpr::And(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_not(&mut self) -> Result<WhenExpr, AcddError> {
        if matches!(self.peek(), Some(Token::Bang)) {
            self.next();
            let inner = self.parse_not()?;
            return Ok(WhenExpr::Not(Box::new(inner)));
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<WhenExpr, AcddError> {
        match self.next() {
            Some(Token::Ident(name)) => {
                if let Some((root_str, rest)) = name.split_once('.') {
                    let root = NamespaceRoot::from_str(root_str)?;
                    let path: Vec<String> = rest.split('.').map(str::to_owned).collect();
                    if path.is_empty() || path.iter().any(String::is_empty) {
                        return Err(AcddError::new(
                            ErrorCode::WorkflowSchemaInvalid,
                            format!("malformed namespace reference '{name}' in when expression"),
                        ));
                    }
                    Ok(WhenExpr::Ref { root, path })
                } else {
                    Ok(WhenExpr::Tag(name))
                }
            }
            Some(Token::LParen) => {
                let expr = self.parse_or()?;
                match self.next() {
                    Some(Token::RParen) => Ok(expr),
                    _ => Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        "unclosed '(' in when expression",
                    )),
                }
            }
            Some(tok) => Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("unexpected token {tok:?} in when expression"),
            )),
            None => Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "unexpected end of when expression",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn when_expression_parser_and_eval_matrix() {
        let allowed = BTreeSet::from([
            "code".to_owned(),
            "docs".to_owned(),
            "db_migration".to_owned(),
        ]);

        let eval_cases: &[(&str, &[&str], bool, &str)] = &[
            ("code", &["code"], true, "code"),
            ("code", &["docs"], false, "code"),
            ("code", &["default"], false, "code"),
            ("default", &["default"], true, "default"),
            ("!docs", &["code"], true, "!docs"),
            ("!docs", &["docs"], false, "!docs"),
            ("code + !docs", &["code"], true, "code & !docs"),
            ("code & !docs", &["code", "docs"], false, "code & !docs"),
            ("code + !docs", &["code", "docs"], false, "code & !docs"),
            (
                "(code | docs) & !db_migration",
                &["docs"],
                true,
                "(code | docs) & !db_migration",
            ),
            (
                "(code | docs) && !db_migration",
                &["docs", "db_migration"],
                false,
                "(code | docs) & !db_migration",
            ),
            ("default || code", &["default"], true, "default | code"),
        ];

        let empty_gates = BTreeSet::new();
        for &(raw, tags, expect_eval, expect_norm) in eval_cases {
            let expr = WhenExpr::parse(raw).expect("valid when");
            expr.validate_with_gates(&allowed, &empty_gates, "test")
                .expect("known tags");
            let tag_vec: Vec<String> = tags.iter().map(|s| (*s).to_owned()).collect();
            let ctx = WhenEvalContext {
                tags: &tag_vec,
                ..Default::default()
            };
            assert_eq!(expr.eval_with(&ctx), expect_eval, "eval {raw} on {tags:?}");
            assert_eq!(expr.to_string(), expect_norm, "norm {raw}");
        }

        let bad_cases: &[(&str, bool)] = &[
            ("", false),
            ("(code", false),
            ("code)", false),
            ("& code", false),
            ("code &", false),
            ("unknown_tag", true),
        ];

        for &(raw, parses_ok) in bad_cases {
            let parsed = WhenExpr::parse(raw);
            if parses_ok {
                let expr = parsed.expect("should parse");
                let err = expr
                    .validate_with_gates(&allowed, &empty_gates, "test")
                    .expect_err("unknown tag");
                assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid);
            } else {
                let err = parsed.expect_err("should fail parse");
                assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid);
            }
        }

        // Extended namespaces: tags.*, spec.*, input.*, <gate_id>.*, item.*, event.*, diff.*
        let known_gates = BTreeSet::from(["poll".to_owned(), "blueprint".to_owned()]);
        let spec_val = json!({ "tasks": [] });
        let input_val = json!({ "channels": ["telegram"] });
        let item_val = json!({ "is_new": true, "muted": false });
        let event_val = json!({ "is_push": true });
        let diff_val = json!({ "has_changes": false });
        let gate_map = BTreeMap::from([("poll".to_owned(), json!({ "items": [1] }))]);
        let tag_vec = vec!["code".to_owned()];
        let ctx = WhenEvalContext {
            tags: &tag_vec,
            spec: Some(SpecWhenView(&spec_val)),
            input: Some(WhenPayloadView(&input_val)),
            item: Some(WhenPayloadView(&item_val)),
            event: Some(WhenPayloadView(&event_val)),
            diff: Some(DiffWhenView(&diff_val)),
            gates: Some(GateStatusMap(&gate_map)),
        };
        for &(raw, expected) in &[
            ("tags.code & !spec.tasks", true),
            ("input.channels & event.is_push", true),
            ("item.is_new & !item.muted", true),
            ("poll.items | diff.has_changes", true),
            ("diff.has_changes", false),
            ("(spec.tasks | blueprint.tasks) & !docs", false),
        ] {
            let expr = WhenExpr::parse(raw).expect("extended when parses");
            expr.validate_with_gates(&allowed, &known_gates, "extended")
                .expect("extended when validates");
            assert_eq!(expr.eval_with(&ctx), expected, "eval_with {raw}");
        }
        for bad_ns in &[".foo", "spec.", "spec..tasks"] {
            let err = WhenExpr::parse(bad_ns).expect_err("malformed dotted ref");
            assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid);
        }
        let unknown_gate = WhenExpr::parse("unknown_ns.field").expect("parses as gate ref");
        let err = unknown_gate
            .validate_with_gates(&allowed, &known_gates, "extended")
            .expect_err("unknown namespace must fail closed");
        assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid);
    }
}
