//! Path text operations of a profile's declared path syntax: the one segmenter for reference
//! expressions. Shared code asks it and never names a separator.

use super::type_syntax::TypeSyntax;
use std::borrow::Cow;

impl TypeSyntax {
    /// Whether the profile has path syntax; data formats declare none and keep every expression whole.
    fn has_path(&self) -> bool {
        !self.separator.is_empty()
    }

    /// Non-empty segments of `expression`; no separator yields the whole expression, empty yields none.
    pub fn segments<'a>(&self, expression: &'a str) -> impl Iterator<Item = &'a str> + use<'a, '_> {
        // A no-path profile splits on NUL, which text never contains: the whole expression is one segment.
        let separator = if self.has_path() {
            self.separator
        } else {
            "\0"
        };
        expression
            .split(separator)
            .map(str::trim)
            .filter(|segment| !segment.is_empty())
    }

    /// Last segment, also across a dotted receiver call (`x.f`, `T::f`); the whole expression without path syntax.
    pub fn last<'a>(&self, expression: &'a str) -> &'a str {
        let trimmed = expression.trim();
        if !self.has_path() {
            return trimmed;
        }
        let receiver_tail = trimmed.rsplit_once('.').map_or(trimmed, |(_, tail)| tail);
        self.split_last(receiver_tail)
            .map_or(receiver_tail, |(_, tail)| tail)
            .trim()
    }

    /// Splits at the last separator into owner path and member.
    pub fn split_last<'a>(&self, expression: &'a str) -> Option<(&'a str, &'a str)> {
        if !self.has_path() {
            return None;
        }
        expression.rsplit_once(self.separator)
    }

    /// Splits at the first separator into head and tail.
    pub fn split_first<'a>(&self, expression: &'a str) -> Option<(&'a str, &'a str)> {
        if !self.has_path() {
            return None;
        }
        expression.split_once(self.separator)
    }

    /// Dotted lookup form (`a::b` as `a.b`); borrowed when already dotted.
    pub fn dotted<'a>(&self, expression: &'a str) -> Cow<'a, str> {
        if self.separator == "." || !self.has_path() || !expression.contains(self.separator) {
            Cow::Borrowed(expression)
        } else {
            Cow::Owned(expression.replace(self.separator, "."))
        }
    }

    /// Profile spelling of a dotted lookup path (`a.b` as `a::b`).
    pub fn from_dotted<'a>(&self, dotted: &'a str) -> Cow<'a, str> {
        if self.separator == "." || !self.has_path() {
            Cow::Borrowed(dotted)
        } else {
            Cow::Owned(dotted.replace('.', self.separator))
        }
    }

    /// `expression` without any generic argument list, whitespace, or leading root separator, keeping the path after it
    /// (`Row::<fn() -> i32>::parse` as `Row::parse`); borrowed when it has neither.
    pub fn without_generics<'a>(&self, expression: &'a str) -> Cow<'a, str> {
        let trimmed = expression.trim().trim_start_matches(self.separator);
        if !trimmed.contains(|c: char| c.is_whitespace() || self.opens(c)) {
            return Cow::Borrowed(trimmed);
        }
        // Block expressions (`{ 4 >> 1 }`) inside the arguments hide their own angle brackets.
        let (mut depth, mut braces) = (0usize, 0usize);
        let mut previous = '\0';
        let mut out = String::with_capacity(trimmed.len());
        for c in trimmed.chars() {
            if depth > 0 && c == '{' {
                braces += 1;
            } else if depth > 0 && c == '}' {
                braces = braces.saturating_sub(1);
            } else if braces == 0 && self.opens(c) {
                if depth == 0 {
                    out.truncate(out.trim_end_matches(self.separator).len()); // turbofish `::<`
                }
                depth += 1;
            } else if depth > 0
                && braces == 0
                && previous != '-'
                && self.generics.iter().any(|&(_, close)| c == close)
            {
                depth -= 1;
            } else if depth == 0 && !c.is_whitespace() {
                out.push(c);
            }
            previous = c;
        }
        Cow::Owned(out)
    }
}

#[cfg(test)]
mod tests {
    use crate::languages::types::{
        dotted_any, is_root_file, syntax_for_language, RelativeRoot, TypeSyntax, DOTTED,
    };

    #[cfg(all(
        feature = "lang-rust",
        feature = "lang-python",
        feature = "lang-typescript"
    ))]
    #[test]
    fn segments_matrix_per_language() {
        let rows: Vec<(&str, &str, Vec<&str>)> = vec![
            ("rust", "crate::a::B", vec!["crate", "a", "B"]),
            ("rust", "::root", vec!["root"]),
            #[cfg(feature = "lang-cpp")]
            ("cpp", "a::b", vec!["a", "b"]),
            ("python", "..pkg.mod", vec!["pkg", "mod"]),
            ("typescript", "A.B.C", vec!["A", "B", "C"]),
            ("go", "single", vec!["single"]),
            ("rust", "", vec![]),
            ("json", "a::b", vec!["a::b"]),
            ("json", "a.b", vec!["a.b"]),
            ("css", "a.b", vec!["a.b"]),
        ];
        for (language, expression, expected) in rows {
            let got: Vec<_> = syntax_for_language(language).segments(expression).collect();
            assert_eq!(got, expected, "{language} {expression}");
        }
    }

    #[cfg(all(
        feature = "lang-rust",
        feature = "lang-python",
        feature = "lang-typescript"
    ))]
    #[test]
    fn relative_roots_and_dotted_forms() {
        let rust = syntax_for_language("rust");
        for (expression, expected) in [
            ("Row::<fn() -> i32>::parse", "Row::parse"),
            ("Row::<{ 4 >> 1 }>::parse", "Row::parse"),
            ("Vec < T >", "Vec"),
            ("a :: b", "a::b"),
            ("plain::path", "plain::path"),
        ] {
            assert_eq!(rust.without_generics(expression), expected, "{expression}");
        }
        assert!(matches!(
            rust.without_generics("a::b"),
            std::borrow::Cow::Borrowed(_)
        ));
        let relative = |syntax: &TypeSyntax, expression| {
            syntax
                .relative(expression)
                .map(|r| (r.root, r.kind, r.depth, r.rest))
        };
        assert_eq!(
            relative(rust, "super::super::x"),
            Some(("super", RelativeRoot::Parent, 2, "x"))
        );
        assert!(rust.is_absolute("::root") && rust.relative("a::b").is_none());
        assert_eq!(
            relative(syntax_for_language("python"), "..pkg.mod"),
            Some((".", RelativeRoot::Current, 2, "pkg.mod"))
        );
        assert_eq!(rust.dotted("a::b").as_ref(), "a.b");
        assert_eq!(DOTTED.dotted("a.b").as_ref(), "a.b");
        assert_eq!(dotted_any("a::b.c").as_ref(), "a.b.c");
        #[cfg(feature = "lang-cpp")]
        assert_eq!(syntax_for_language("cpp").last("ns::Type"), "Type");
        assert!(is_root_file("src/mod.rs", false) && !is_root_file("svc/go.mod", false));
        for language in ["json", "css"] {
            let syntax = syntax_for_language(language);
            assert_eq!(syntax.last("a.b"), "a.b", "{language}");
            assert!(
                !syntax.is_scope_qualified("a.b") && !syntax.is_absolute("a.b"),
                "{language}"
            );
        }
        assert_eq!(rust.last("recv.method"), "method");
    }
}
