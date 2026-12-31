use crate::models::tags::LanguageId;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReturnTypeNode {
    /// Preserves the proven receiver type (`Self`).
    SelfReceiver,
    /// Explicit unknown/opaque payload (`_`).
    Unknown,
    /// Named nominal or primitive type (`Playwright.Locator`, `rusqlite::Rows`, `str`).
    Named(String),
    /// Fixed-arity tuple (`(&str, &str)`).
    Tuple(Vec<ReturnTypeNode>),
    /// Rust reference (`&T` or `&mut T`).
    Reference {
        mutable: bool,
        inner: Box<ReturnTypeNode>,
    },
    /// Generic wrapper or applied type (`Option<T>`, `Result<T, E>`, `Promise<T>`, `Iterator<T>`, `QuerySet<T>`).
    Applied {
        base: String,
        args: Vec<ReturnTypeNode>,
    },
}

impl ReturnTypeNode {
    /// Visits every concrete nominal/applied type name inside this compiled return type.
    pub fn visit_named(&self, visitor: &mut impl FnMut(&str)) {
        match self {
            Self::Named(name) => visitor(name),
            Self::Reference { inner, .. } => inner.visit_named(visitor),
            Self::Tuple(items) => {
                for item in items {
                    item.visit_named(visitor);
                }
            }
            Self::Applied { base, args } => {
                visitor(base);
                for arg in args {
                    arg.visit_named(visitor);
                }
            }
            Self::SelfReceiver | Self::Unknown => {}
        }
    }
}

/// Validated, pre-parsed compound return specification serialized as a string in `.toml` manifests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReturnTypeSpec {
    raw: String,
    compiled: ReturnTypeNode,
}

impl ReturnTypeSpec {
    /// Parses and validates a return specification once at manifest compile/load time.
    pub fn parse(raw: impl Into<String>) -> Result<Self> {
        let raw = raw.into();
        let trimmed = raw.trim();
        ensure!(
            !trimmed.is_empty() && trimmed.len() <= 4096 && !trimmed.chars().any(char::is_control),
            "invalid return type specification"
        );
        let compiled = parse_return_type_node(trimmed, 0)?;
        Ok(Self {
            raw: trimmed.to_owned(),
            compiled,
        })
    }

    /// Returns the pre-parsed return-type AST.
    pub fn compiled(&self) -> &ReturnTypeNode {
        &self.compiled
    }
}

impl Serialize for ReturnTypeSpec {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.raw)
    }
}

impl<'de> Deserialize<'de> for ReturnTypeSpec {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(raw).map_err(serde::de::Error::custom)
    }
}

fn split_top_level_args(input: &str) -> Result<Vec<&str>> {
    let mut parts = Vec::new();
    let res = crate::languages::types::split_top_level_delimited(
        input,
        crate::languages::types::DelimitedSplitOptions {
            delimiter: ',',
            track_angles: true,
            track_brackets: true,
            track_quotes: false,
            strict: true,
        },
        |piece, is_tail| {
            if is_tail {
                if !piece.is_empty() {
                    parts.push(piece);
                } else if !parts.is_empty() {
                    return Err("trailing comma in return type");
                }
            } else {
                if piece.is_empty() {
                    return Err("empty type argument in return type");
                }
                parts.push(piece);
            }
            Ok(())
        },
    );
    match res {
        Ok(()) => {}
        Err(Ok(crate::languages::types::DelimitedSplitError::UnbalancedClose(ch))) => {
            anyhow::bail!("unbalanced '{ch}' in return type");
        }
        Err(Ok(crate::languages::types::DelimitedSplitError::UnbalancedOpen)) => {
            anyhow::bail!("unbalanced delimiters in return type");
        }
        Err(Err(msg)) => anyhow::bail!("{msg}"),
    }
    ensure!(parts.len() <= 16, "return type arity exceeds bound");
    Ok(parts)
}

fn find_matching_close(input: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    for (idx, ch) in input.char_indices() {
        if ch == open {
            depth += 1;
        } else if ch == close {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(idx);
            }
        }
    }
    None
}

fn parse_return_type_node(raw: &str, depth: usize) -> Result<ReturnTypeNode> {
    ensure!(
        depth <= crate::languages::types::MAX_VALUE_FLOW_TYPE_DEPTH,
        "return type nesting exceeds MAX_VALUE_FLOW_TYPE_DEPTH"
    );
    let trimmed = raw.trim();
    ensure!(!trimmed.is_empty(), "empty return type");
    if trimmed == "Self" {
        return Ok(ReturnTypeNode::SelfReceiver);
    }
    if trimmed == "_" {
        return Ok(ReturnTypeNode::Unknown);
    }
    if let Some(rest) = trimmed.strip_prefix('&') {
        let rest = rest.trim_start();
        let (mutable, inner) = if let Some(after) = rest.strip_prefix("mut ") {
            (true, after.trim_start())
        } else {
            (false, rest)
        };
        return Ok(ReturnTypeNode::Reference {
            mutable,
            inner: Box::new(parse_return_type_node(inner, depth + 1)?),
        });
    }
    if trimmed.starts_with('(') {
        let close = find_matching_close(trimmed, '(', ')')
            .filter(|idx| *idx + 1 == trimmed.len())
            .ok_or_else(|| anyhow::anyhow!("malformed tuple return type '{trimmed}'"))?;
        let inner = trimmed[1..close].trim();
        let items = split_top_level_args(inner)?;
        ensure!(!items.is_empty(), "empty tuple return type");
        if items.len() == 1 && !inner.contains(',') {
            return parse_return_type_node(items[0], depth + 1);
        }
        let parsed = items
            .into_iter()
            .map(|item| parse_return_type_node(item, depth + 1))
            .collect::<Result<Vec<_>>>()?;
        return Ok(ReturnTypeNode::Tuple(parsed));
    }
    if let Some((open_idx, open_ch, close_ch)) = trimmed.char_indices().find_map(|(i, c)| match c {
        '<' => Some((i, '<', '>')),
        '[' => Some((i, '[', ']')),
        _ => None,
    }) {
        let rest = &trimmed[open_idx..];
        let close_rel = find_matching_close(rest, open_ch, close_ch)
            .filter(|idx| *idx + 1 == rest.len())
            .ok_or_else(|| anyhow::anyhow!("malformed generic return type '{trimmed}'"))?;
        let base = trimmed[..open_idx].trim();
        ensure!(
            !base.is_empty() && !base.chars().any(char::is_whitespace),
            "invalid generic base '{base}'"
        );
        let args = split_top_level_args(&rest[1..close_rel])?
            .into_iter()
            .map(|arg| parse_return_type_node(arg, depth + 1))
            .collect::<Result<Vec<_>>>()?;
        ensure!(!args.is_empty(), "generic return type requires arguments");
        return Ok(ReturnTypeNode::Applied {
            base: base.to_owned(),
            args,
        });
    }
    ensure!(
        !trimmed.chars().any(char::is_whitespace)
            && !trimmed.contains(['<', '>', '(', ')', '[', ']', ',']),
        "invalid return type name '{trimmed}'"
    );
    Ok(ReturnTypeNode::Named(trimmed.to_owned()))
}

/// Receiver type rule configuration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReceiverTypeRule {
    /// Type name.
    pub name: String,
    /// Module name.
    pub module: Option<String>,
    /// Export name.
    pub export: Option<String>,
    /// Member names.
    pub members: Vec<String>,
    /// Property mappings.
    pub properties: std::collections::BTreeMap<String, String>,
    /// Callback callee names.
    pub callback_callees: Vec<String>,
    /// Whether type is generic.
    pub generic: bool,
    /// Argument factories.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub argument_factories: Vec<ReceiverArgumentFactory>,
    /// Declarative member return types (supporting compound generic wrappers).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub member_returns: std::collections::BTreeMap<String, ReturnTypeSpec>,
    /// Declarative call return types (supporting compound generic wrappers).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub call_returns: std::collections::BTreeMap<String, ReturnTypeSpec>,
}

/// Receiver argument factory configuration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReceiverArgumentFactory {
    /// Callee API.
    pub callee: crate::languages::manifests::projections::Api,
    /// Positional argument index.
    pub argument: usize,
    /// Recognized literals.
    pub literals: Vec<String>,
}

impl ReceiverArgumentFactory {
    pub(in super::super) fn validate(&self, language: LanguageId) -> Result<()> {
        ensure!(
            matches!(language, LanguageId::Javascript | LanguageId::Typescript),
            "argument factories require JavaScript or TypeScript"
        );
        let crate::languages::manifests::projections::Api::GlobalMember {
            receiver: global,
            member,
        } = &self.callee
        else {
            anyhow::bail!("argument factory requires global_member");
        };
        ensure!(
            self.argument < 4 && !self.literals.is_empty() && self.literals.len() <= 32,
            "invalid argument factory bounds"
        );
        let mut unique = std::collections::HashSet::new();
        ensure!(
            self.literals.iter().all(|literal| !literal.is_empty()
                && literal.len() <= 256
                && !literal.chars().any(char::is_control)
                && unique.insert(literal)),
            "invalid or duplicate argument factory literal"
        );
        ensure!(
            [global, member].iter().all(|name| !name.is_empty()
                && name.len() <= 4096
                && !name.chars().any(char::is_whitespace)
                && !name.chars().any(char::is_control)),
            "invalid argument factory API"
        );
        Ok(())
    }
}
