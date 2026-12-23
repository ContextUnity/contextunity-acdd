//! Leaf value types shared by the value-flow model and framework facts.

use serde::{Deserialize, Serialize};

pub(in crate::semantic) trait ProjectionFact {
    fn valid(&self) -> bool;
}

pub(in crate::semantic) fn bounded_projection_vector<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + ProjectionFact,
{
    let values = Vec::<T>::deserialize(d)?;
    if values.len() > 128 {
        return Err(serde::de::Error::custom(
            "projection vector exceeds 128 entries",
        ));
    }
    if values.iter().any(|value| !value.valid()) {
        return Err(serde::de::Error::custom(
            "invalid configured projection fact",
        ));
    }
    Ok(values)
}

#[derive(
    Clone, Copy, Debug, Default, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize,
)]
#[serde(deny_unknown_fields)]
/// A source location using a one-based line and zero-based column.
pub struct SourcePosition {
    /// One-based source line.
    pub line: usize,
    /// Zero-based source column.
    pub column: usize,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
/// A bounded type expression extracted from source.
pub enum TypeExpr {
    /// Type identified by a declaration name.
    Named {
        /// Declared type name.
        name: String,
    },
    /// Generic type with resolved type arguments.
    Applied {
        /// Generic type name.
        base: String,
        /// Type arguments in source order.
        args: Vec<TypeExpr>,
    },
    /// Element type carried by a range expression.
    Range {
        /// Range element type.
        item: Box<TypeExpr>,
    },
    /// Element type of a fixed-size array.
    Array {
        /// Array element type.
        item: Box<TypeExpr>,
    },
    /// Explicit type arguments attached to a call.
    CallArguments {
        /// Explicit type arguments in source order.
        args: Vec<TypeExpr>,
    },
    /// Annotated type reference normalised by its profile: path segments, generic arguments, and
    /// reference/mutability flags, free of language syntax.
    Path {
        /// Path segments in source order; the last is the base type name.
        segments: Vec<String>,
        /// Generic arguments in source order.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        args: Vec<TypeExpr>,
        /// Whether the annotation borrows or references the type.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        reference: bool,
        /// Whether the reference is mutable.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        mutable: bool,
    },
    /// No type could be established.
    Unknown,
}

impl TypeExpr {
    /// Dotted type path of a [`Self::Path`] annotation (`pkg.mod.Cls`), the language-neutral name.
    pub(crate) fn qualified_name(&self) -> Option<String> {
        match self {
            Self::Path { segments, .. } => Some(segments.join(".")),
            _ => None,
        }
    }

    /// The type as declared (`Promise<Widget>`); empty when unknown.
    pub(crate) fn declared_text(&self) -> String {
        let mut output = String::new();
        self.write_declared(&mut output);
        output
    }

    fn write_declared(&self, output: &mut String) {
        match self {
            Self::Named { name } | Self::Applied { base: name, .. } => output.push_str(name),
            Self::Path { segments, .. } => output.push_str(&segments.join(".")),
            Self::Range { item } | Self::Array { item } => item.write_declared(output),
            Self::CallArguments { args } => args.iter().for_each(|a| a.write_declared(output)),
            Self::Unknown => {}
        }
        if let Self::Applied { args, .. } | Self::Path { args, .. } = self {
            if args.is_empty() && matches!(self, Self::Path { .. }) {
                return;
            }
            output.push('<');
            for (index, arg) in args.iter().enumerate() {
                if index > 0 {
                    output.push_str(", ");
                }
                arg.write_declared(output);
            }
            output.push('>');
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// A parameter annotation as written, with its profile-normalised type reference.
pub struct TypeAnnotation {
    /// Annotation text as declared in source.
    pub text: String,
    /// Normalised reference; [`TypeExpr::Unknown`] when the annotation is not a plain type path.
    pub expr: TypeExpr,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// A member exposed by an object expression.
pub struct ObjectMember {
    /// Public member name.
    pub name: String,
    /// Member declaration position.
    pub position: SourcePosition,
    /// Proven declaration name when the public member is an alias.
    #[serde(default, skip_serializing_if = "ObjectMemberTarget::is_same_name")]
    pub target: ObjectMemberTarget,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
/// Closed declaration identity for a projected object member.
pub enum ObjectMemberTarget {
    /// The declaration has the public member name.
    #[default]
    SameName,
    /// The public member aliases this proven declaration.
    Alias {
        /// Actual callable declaration name.
        name: String,
    },
}

impl ObjectMemberTarget {
    fn is_same_name(&self) -> bool {
        matches!(self, Self::SameName)
    }
}

impl ObjectMember {
    /// The declaration name paired with the persisted declaration position.
    pub fn declaration_name(&self) -> &str {
        match &self.target {
            ObjectMemberTarget::SameName => &self.name,
            ObjectMemberTarget::Alias { name } => name,
        }
    }
}

pub(super) fn is_false(value: &bool) -> bool {
    !value
}

/// A literal established by extraction, or an observed uncertain value.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StaticString {
    /// A nonempty bounded literal key or request value.
    Literal {
        /// Source literal.
        #[serde(deserialize_with = "literal_string")]
        value: String,
    },
    /// The expression does not establish a literal.
    Unknown,
}

fn literal_string<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let value = String::deserialize(d)?;
    if value.is_empty() || value.len() > 256 || value.chars().any(char::is_control) {
        return Err(serde::de::Error::custom("invalid bounded literal"));
    }
    Ok(value)
}

impl SourcePosition {
    /// Shifts the line by `offset`, saturating at `usize::MAX`.
    pub fn offset_line(&mut self, offset: usize) {
        self.line = self.line.saturating_add(offset);
    }
}

/// Neutral facts carried in a type position; no source language can spell their bases.
#[derive(Clone, Copy)]
pub(crate) enum TypeMarker {
    /// A value narrowed by the guard call it names.
    GuardProof,
    /// The declared "this call proves its argument is `T`" return type.
    Narrows,
    /// A value of a callable's type variable.
    Variable,
    /// The class object that constructs a callable's type variable.
    ClassOfVariable,
}

impl TypeMarker {
    const fn base(self) -> &'static str {
        match self {
            Self::GuardProof => "?guard",
            Self::Narrows => "?narrows",
            Self::Variable => "?var",
            Self::ClassOfVariable => "?class",
        }
    }
}

impl TypeExpr {
    pub(crate) fn mark(marker: TypeMarker, inner: Self) -> Self {
        Self::Applied {
            base: marker.base().to_owned(),
            args: vec![inner],
        }
    }

    /// [`Self::mark`] of a plain name.
    pub(crate) fn mark_name(marker: TypeMarker, name: &str) -> Self {
        Self::mark(
            marker,
            Self::Named {
                name: name.to_owned(),
            },
        )
    }

    /// The type carried under `marker`.
    pub(crate) fn marked(&self, marker: TypeMarker) -> Option<&Self> {
        match self {
            Self::Applied { base, args } if base == marker.base() => args.first(),
            _ => None,
        }
    }

    /// [`Self::marked`] when the carried type is a plain name.
    pub(crate) fn marked_name(&self, marker: TypeMarker) -> Option<&str> {
        match self.marked(marker)? {
            Self::Named { name } => Some(name),
            _ => None,
        }
    }

    /// Marks a parameter `written` as `variable`, or as the class `constructing` it. Any other
    /// mention, or one that is not a `single` argument, is a nameless variable: unprovable.
    pub(crate) fn mark_parameter(
        variable: &str,
        written: &str,
        constructing: Option<&str>,
        single: bool,
    ) -> Option<Self> {
        if single && written == variable {
            return Some(Self::mark_name(TypeMarker::Variable, variable));
        }
        if single && constructing == Some(variable) {
            return Some(Self::mark_name(TypeMarker::ClassOfVariable, variable));
        }
        written
            .split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$')))
            .any(|word| word == variable)
            .then(|| Self::mark(TypeMarker::Variable, Self::Unknown))
    }

    /// Replaces a language's guard wrapper (`Wrapper[T]`) with [`TypeMarker::Narrows`].
    pub(crate) fn declaring_guard(self, wrappers: &[&str]) -> Self {
        match self {
            Self::Applied { base, mut args }
                if args.len() == 1
                    && wrappers.contains(&base.rsplit('.').next().unwrap_or(&base)) =>
            {
                Self::mark(TypeMarker::Narrows, args.remove(0))
            }
            other => other,
        }
    }
}
