/// Maximum nesting of a value-flow type expression and of a normalised annotation.
pub(crate) const MAX_VALUE_FLOW_TYPE_DEPTH: usize = 8;

use crate::semantic::types::primitives::{TypeAnnotation, TypeExpr};

/// What a relative root token is relative to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelativeRoot {
    /// The package or crate root.
    Package,
    /// The requester's own module (or package for leading dots).
    Current,
    /// The module above the requester.
    Parent,
}

/// Annotation vocabulary a profile declares; the parser holds no language knowledge of its own.
pub struct TypeSyntax {
    /// Separator between path segments (`::`, `.`).
    pub separator: &'static str,
    /// Opening and closing delimiters of a generic argument list.
    pub generics: &'static [(char, char)],
    /// Whether `&`, lifetimes, and `mut` prefix the annotation.
    pub references: bool,
    /// Whether a bracketed `[T]` annotation names a slice.
    pub slice: bool,
    /// Delimiter of a union annotation (`A | B`), read as `Union` of its members.
    pub union: Option<char>,
    /// Generic field qualifiers (`ClassVar[T]`, `Readonly<T>`) that wrap a type without changing it.
    pub qualifiers: &'static [&'static str],
    /// Tokens that root a path at the requester (`crate`, `self`, `super`; `.` for leading dots).
    pub relative_roots: &'static [(&'static str, RelativeRoot)],
    /// File names that make their directory a module (`mod.rs`, `__init__.py`, `index.ts`).
    pub module_root_files: &'static [&'static str],
    /// File names that root a whole package (`lib.rs`, `main.rs`); also module roots of their directory.
    pub package_root_files: &'static [&'static str],
    /// Extension of the `<dir>.<ext>` file that is the module of directory `<dir>`.
    pub sibling_module_extension: Option<&'static str>,
}

/// Dotted paths with angle- or square-bracket generics; the default for profiles without overrides.
pub(crate) const DOTTED: TypeSyntax = TypeSyntax {
    separator: ".",
    generics: &[('<', '>'), ('[', ']')],
    references: false,
    slice: false,
    union: None,
    qualifiers: &[],
    relative_roots: &[],
    module_root_files: &[],
    package_root_files: &[],
    sibling_module_extension: None,
};

/// Profiles whose text carries no path syntax (data formats): the empty separator makes every expression one segment.
pub(crate) const NO_PATH: TypeSyntax = TypeSyntax {
    separator: "",
    ..DOTTED
};

impl TypeSyntax {
    /// `(qualifier, T)` when `expression` applies a qualifier to `T`; a bare qualifier names no type.
    pub(crate) fn unqualified<'a>(&self, expression: &'a TypeExpr) -> Option<(&'a str, TypeExpr)> {
        let (name, inner) = match expression {
            TypeExpr::Named { name } => (name, TypeExpr::Unknown),
            TypeExpr::Applied { base, args } if args.len() == 1 => (base, args[0].clone()),
            _ => return None,
        };
        self.qualifiers
            .contains(&self.last(name))
            .then_some((name.as_str(), inner))
    }

    /// Normalises `annotation`; [`TypeExpr::Unknown`] when it is not a plain (generic) type path.
    pub(crate) fn type_ref(&self, annotation: &str) -> TypeExpr {
        self.parse(annotation, 0)
    }

    /// The annotation as written plus its normalised reference.
    pub(crate) fn annotation(&self, annotation: &str) -> TypeAnnotation {
        TypeAnnotation {
            text: annotation.trim().to_owned(),
            expr: self.type_ref(annotation),
        }
    }

    pub(super) fn opens(&self, c: char) -> bool {
        self.generics.iter().any(|&(open, _)| c == open)
    }

    /// `A | B` as a `Union` of its members; `Some(Unknown)` when a member is empty.
    fn parse_union(&self, rest: &str, depth: usize) -> Option<TypeExpr> {
        let members = self.split_top_level(rest, self.union?);
        if members.len() < 2 {
            return None;
        }
        if members.iter().any(|member| member.is_empty()) {
            return Some(TypeExpr::Unknown);
        }
        Some(TypeExpr::Applied {
            base: "Union".to_owned(),
            args: members
                .into_iter()
                .map(|member| self.parse(member, depth + 1))
                .collect(),
        })
    }

    /// Peels `&`, lifetimes, and `mut`; returns the rest with the reference and mutable flags.
    fn peel_references<'a>(&self, mut rest: &'a str) -> (&'a str, bool, bool) {
        let (mut reference, mut mutable) = (false, false);
        while let Some(inner) = rest.strip_prefix('&').filter(|_| self.references) {
            reference = true;
            rest = inner.trim_start();
            if rest.starts_with('\'') {
                rest = rest
                    .split_once(char::is_whitespace)
                    .map_or("", |(_, tail)| tail);
            }
            if let Some(inner) = rest.trim_start().strip_prefix("mut ") {
                mutable = true;
                rest = inner;
            }
            rest = rest.trim_start();
        }
        (rest, reference, mutable)
    }

    /// `[T]` or `[T; N]` as a slice of `T`, wrapped in `&`/`&mut` when borrowed.
    fn parse_slice(
        &self,
        rest: &str,
        (reference, mutable): (bool, bool),
        depth: usize,
    ) -> Option<TypeExpr> {
        if !(self.slice && rest.starts_with('[') && rest.ends_with(']')) {
            return None;
        }
        let element = rest[1..rest.len() - 1]
            .split(';')
            .next()
            .unwrap_or_default();
        let slice = TypeExpr::Applied {
            base: "[]".to_owned(),
            args: vec![self.parse(element, depth + 1)],
        };
        Some(if reference {
            TypeExpr::Applied {
                base: if mutable { "&mut" } else { "&" }.to_owned(),
                args: vec![slice],
            }
        } else {
            slice
        })
    }

    fn parse(&self, annotation: &str, depth: usize) -> TypeExpr {
        if depth >= MAX_VALUE_FLOW_TYPE_DEPTH {
            return TypeExpr::Unknown;
        }
        let rest = crate::ast::syntax::strip_outer_parentheses(annotation.trim());
        if let Some(union) = self.parse_union(rest, depth) {
            return union;
        }
        let (rest, reference, mutable) = self.peel_references(rest);
        if let Some(slice) = self.parse_slice(rest, (reference, mutable), depth) {
            return slice;
        }
        let path = |segments, args| TypeExpr::Path {
            segments,
            args,
            reference,
            mutable,
        };
        let (head, args) = match rest.find(|c| self.opens(c)) {
            Some(open_at) => {
                let closing = self
                    .generics
                    .iter()
                    .find(|&&(open, _)| rest[open_at..].starts_with(open));
                let inner = closing
                    .and_then(|&(_, close)| rest[open_at + 1..].strip_suffix(close))
                    .filter(|inner| self.balanced(inner));
                let Some(inner) = inner else {
                    return TypeExpr::Unknown;
                };
                (&rest[..open_at], self.arguments(inner, depth))
            }
            None => (rest, Vec::new()),
        };
        let head = head.trim();
        let head = head.strip_prefix(self.separator).unwrap_or(head);
        let segments: Vec<String> = head.split(self.separator).map(str::to_owned).collect();
        let is_name = |s: &String| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '_' | '$'))
        };
        if segments.iter().all(is_name) {
            path(segments, args)
        } else {
            TypeExpr::Unknown
        }
    }

    /// Whether every delimiter in `inner` closes within it, so the list ends exactly at its end.
    fn balanced(&self, inner: &str) -> bool {
        let mut level = 0usize;
        for c in inner.chars() {
            if self.opens(c) || c == '(' {
                level += 1;
            } else if self.generics.iter().any(|&(_, close)| c == close) || c == ')' {
                let Some(next) = level.checked_sub(1) else {
                    return false;
                };
                level = next;
            }
        }
        level == 0
    }

    /// Top-level `delimiter`-separated pieces of `text`, trimmed.
    fn split_top_level<'a>(&self, text: &'a str, delimiter: char) -> Vec<&'a str> {
        let (mut level, mut start) = (0usize, 0);
        let mut parts = Vec::new();
        for (index, c) in text.char_indices() {
            if self.opens(c) || c == '(' {
                level += 1;
            } else if self.generics.iter().any(|&(_, close)| c == close) || c == ')' {
                level = level.saturating_sub(1);
            } else if c == delimiter && level == 0 {
                parts.push(&text[start..index]);
                start = index + 1;
            }
        }
        parts.push(&text[start..]);
        parts.into_iter().map(str::trim).collect()
    }

    /// Top-level comma-separated arguments; lifetimes are not type arguments.
    fn arguments(&self, inner: &str, depth: usize) -> Vec<TypeExpr> {
        self.split_top_level(inner, ',')
            .into_iter()
            .filter(|part| !part.is_empty() && !(self.references && part.starts_with('\'')))
            .map(|part| self.parse(part, depth + 1))
            .collect()
    }
}

#[cfg(test)]
mod type_ref_tests {
    use super::*;

    const RUST: TypeSyntax = TypeSyntax {
        separator: "::",
        generics: &[('<', '>')],
        references: true,
        slice: true,
        ..DOTTED
    };

    fn path(segments: &[&str], args: Vec<TypeExpr>, reference: bool, mutable: bool) -> TypeExpr {
        let segments = segments.iter().map(|s| (*s).to_owned()).collect();
        TypeExpr::Path {
            segments,
            args,
            reference,
            mutable,
        }
    }

    fn leaf(name: &str) -> TypeExpr {
        path(&[name], vec![], false, false)
    }

    #[test]
    fn type_ref_matrix() {
        let slice = TypeExpr::Applied {
            base: "&".into(),
            args: vec![TypeExpr::Applied {
                base: "[]".into(),
                args: vec![leaf("u8")],
            }],
        };
        let map = path(
            &["Map"],
            vec![leaf("K"), path(&["Vec"], vec![leaf("V")], false, false)],
            false,
            false,
        );
        let rows = [
            (
                &RUST,
                "&mut Foo<T>",
                path(&["Foo"], vec![leaf("T")], true, true),
            ),
            (
                &RUST,
                "&'a std::fmt::Display",
                path(&["std", "fmt", "Display"], vec![], true, false),
            ),
            (&RUST, "Map<K, Vec<V>>", map),
            (
                &RUST,
                "Cow<'a, str>",
                path(&["Cow"], vec![leaf("str")], false, false),
            ),
            (&RUST, "&Syntax<'_>", path(&["Syntax"], vec![], true, false)),
            (&RUST, "&[u8]", slice),
            (
                &RUST,
                "Größe::Ünit",
                path(&["Größe", "Ünit"], vec![], false, false),
            ),
            (
                &RUST,
                "::std::convert::From<u8>",
                path(&["std", "convert", "From"], vec![leaf("u8")], false, false),
            ),
            (&RUST, "dyn Shape", TypeExpr::Unknown),
            (
                &RUST,
                "storage_api::Connection<u8>::Item<u8>",
                TypeExpr::Unknown,
            ),
            (&RUST, "", TypeExpr::Unknown),
            (
                &DOTTED,
                "pkg.mod.Cls",
                path(&["pkg", "mod", "Cls"], vec![], false, false),
            ),
            (
                &DOTTED,
                "list[Foo]",
                path(&["list"], vec![leaf("Foo")], false, false),
            ),
            (
                &DOTTED,
                "Promise<Foo>",
                path(&["Promise"], vec![leaf("Foo")], false, false),
            ),
            (&DOTTED, "Foo[]", leaf("Foo")),
            (&DOTTED, "Foo | None", TypeExpr::Unknown),
        ];
        for (syntax, annotation, expected) in rows {
            assert_eq!(syntax.type_ref(annotation), expected, "{annotation}");
        }
    }

    #[test]
    fn deeply_nested_generics_truncate_to_unknown() {
        let deep = format!("{}T{}", "A<".repeat(12), ">".repeat(12));
        let mut expression = DOTTED.type_ref(&deep);
        let mut depth = 0;
        while let TypeExpr::Path { args, .. } = expression {
            expression = args.into_iter().next().expect("nested argument");
            depth += 1;
        }
        assert_eq!(
            (expression, depth),
            (
                TypeExpr::Unknown,
                crate::languages::types::MAX_VALUE_FLOW_TYPE_DEPTH
            )
        );
    }
}
