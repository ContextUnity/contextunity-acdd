//! Relative roots of a profile's path syntax (`crate`, `self`, `super`, leading dots).

use super::type_syntax::{RelativeRoot, TypeSyntax};

/// A reference expression split into its relative root and the segments below it.
#[derive(Debug, PartialEq, Eq)]
pub struct RelativePath<'a> {
    /// Declared root token (`crate`, `self`, `super`, `.`).
    pub root: &'static str,
    /// Meaning of the root token.
    pub kind: RelativeRoot,
    /// Consecutive leading roots (`super::super` = 2, `..pkg` = 2).
    pub depth: usize,
    /// Expression below the roots.
    pub rest: &'a str,
}

impl TypeSyntax {
    /// Whether a path separator, distinct from member access, qualifies the expression.
    pub fn is_scope_qualified(&self, expression: &str) -> bool {
        self.separator != "." && self.split_first(expression).is_some()
    }

    /// Whether the expression is rooted at the namespace origin (leading separator); never without path syntax.
    pub fn is_absolute(&self, expression: &str) -> bool {
        self.separator != "."
            && self
                .split_first(expression)
                .is_some_and(|(head, _)| head.is_empty())
    }

    /// The declared relative root `expression` starts with, if any.
    pub fn relative<'a>(&self, expression: &'a str) -> Option<RelativePath<'a>> {
        let (mut rest, mut depth, mut found) = (expression, 0, None);
        'roots: loop {
            for &(root, kind) in self.relative_roots {
                let next = if root == self.separator {
                    rest.strip_prefix(root)
                } else {
                    rest.strip_prefix(root).and_then(|tail| {
                        tail.strip_prefix(self.separator)
                            .or(tail.is_empty().then_some(tail))
                    })
                };
                if let Some(next) = next {
                    (rest, depth, found) = (next, depth + 1, Some((root, kind)));
                    continue 'roots;
                }
            }
            break;
        }
        found.map(|(root, kind)| RelativePath {
            root,
            kind,
            depth,
            rest,
        })
    }

    /// Declared token for relative root `kind` (`crate` for the package root), if any.
    pub fn root_token(&self, kind: RelativeRoot) -> Option<&'static str> {
        self.relative_roots
            .iter()
            .find(|(_, k)| *k == kind)
            .map(|(root, _)| *root)
    }

    /// What a relative root token means (`crate` is the package root), if declared.
    pub fn root_kind(&self, token: &str) -> Option<RelativeRoot> {
        self.relative_roots
            .iter()
            .find(|(root, _)| *root == token)
            .map(|(_, kind)| *kind)
    }
}

fn token_rooted() -> impl Iterator<Item = &'static TypeSyntax> {
    crate::languages::profiles()
        .map(|profile| profile.type_syntax())
        .filter(|syntax| {
            syntax
                .relative_roots
                .iter()
                .any(|(root, _)| *root != syntax.separator)
        })
}

/// Path syntax and relative path of `expression` when it starts with a token root (`crate::x`) of
/// any compiled profile.
pub fn token_relative_any(expression: &str) -> Option<(&'static TypeSyntax, RelativePath<'_>)> {
    token_rooted().find_map(|syntax| syntax.relative(expression).map(|path| (syntax, path)))
}

/// SQL `GLOB` patterns matching expressions that start with a token root of any compiled profile.
pub fn token_relative_globs() -> Vec<String> {
    let globs: std::collections::BTreeSet<_> = token_rooted()
        .flat_map(|syntax| {
            syntax
                .relative_roots
                .iter()
                .map(|(root, _)| format!("{root}{}*", syntax.separator))
        })
        .collect();
    globs.into_iter().collect()
}
