//! Compile-time generated language vocabulary SSOT lookups.
//!
//! Backed by sorted static slices emitted from `crates/acdd-index/vocabularies/`
//! by `crates/acdd-index/build_vocabularies.rs` (generated offline via
//! `scripts/generate_vocabularies.py`). All queries are `O(log N)` binary
//! searches with zero heap allocations and zero runtime SDK dependencies.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/generated_vocabularies.rs"));
}

/// Generated single-key language vocabulary tables.
#[derive(Clone, Copy)]
pub(crate) enum Vocab {
    PythonStdlib,
    #[cfg(feature = "lang-python")]
    PythonBuiltin,
    #[cfg(feature = "lang-python")]
    PythonBuiltinType,
    #[cfg(feature = "lang-python")]
    PythonBuiltinGeneric,
    #[cfg(feature = "lang-typescript")]
    TsStdlib,
    #[cfg(feature = "lang-typescript")]
    TsBuiltin,
    #[cfg(feature = "lang-typescript")]
    TsBuiltinType,
    #[cfg(feature = "lang-typescript")]
    TsDomGlobal,
    #[cfg(feature = "lang-go")]
    GoStdlib,
    #[cfg(feature = "lang-go")]
    GoBuiltin,
    #[cfg(feature = "lang-rust")]
    RustStdlib,
    #[cfg(feature = "lang-rust")]
    RustBuiltin,
    #[cfg(feature = "lang-bash")]
    BashBuiltin,
}

/// Generated `(receiver, member)` language vocabulary tables.
#[derive(Clone, Copy)]
pub(crate) enum MemberVocab {
    #[cfg(feature = "lang-python")]
    Python,
    #[cfg(feature = "lang-rust")]
    Rust,
    #[cfg(feature = "lang-typescript")]
    TypeScript,
    #[cfg(feature = "lang-html")]
    TemplateFilter,
}

/// Generated `(module, symbol) -> canonical_class` vocabulary tables.
#[derive(Clone, Copy)]
pub(crate) enum ClassVocab {
    PythonClass,
    PythonFactory,
}

#[cfg(any(
    feature = "lang-python",
    feature = "lang-typescript",
    feature = "lang-go",
    feature = "lang-rust",
    feature = "lang-bash",
    feature = "lang-html"
))]
#[inline]
fn contains(table: &[&str], value: &str) -> bool {
    table.binary_search(&value).is_ok()
}

#[cfg(any(
    feature = "lang-python",
    feature = "lang-typescript",
    feature = "lang-rust",
    feature = "lang-html"
))]
#[inline]
fn member_contains(table: &[(&str, &[&str])], receiver: &str, member: &str) -> bool {
    table
        .binary_search_by_key(&receiver, |(key, _)| key)
        .ok()
        .is_some_and(|idx| contains(table[idx].1, member))
}

#[cfg(feature = "lang-python")]
#[inline]
fn lookup_triple<'a>(
    table: &'a [(&str, &str, &str)],
    first: &str,
    second: &str,
) -> Option<&'a str> {
    table
        .binary_search_by(|(a, b, _)| a.cmp(&first).then_with(|| b.cmp(&second)))
        .ok()
        .map(|idx| table[idx].2)
}

/// Reports whether `value` is present in the generated `vocab` table.
pub(crate) fn has(vocab: Vocab, value: &str) -> bool {
    let _ = value;
    match vocab {
        #[cfg(feature = "lang-python")]
        Vocab::PythonStdlib => contains(generated::PYTHON_STDLIB, value),
        #[cfg(not(feature = "lang-python"))]
        Vocab::PythonStdlib => false,
        #[cfg(feature = "lang-python")]
        Vocab::PythonBuiltin => contains(generated::PYTHON_BUILTINS, value),
        #[cfg(feature = "lang-python")]
        Vocab::PythonBuiltinType => contains(generated::PYTHON_BUILTIN_TYPES, value),
        #[cfg(feature = "lang-python")]
        Vocab::PythonBuiltinGeneric => contains(generated::PYTHON_BUILTIN_GENERICS, value),
        #[cfg(feature = "lang-typescript")]
        Vocab::TsStdlib => {
            contains(generated::TS_STDLIB, value)
                || value
                    .strip_prefix("node:")
                    .filter(|bare| !bare.starts_with("node:"))
                    .is_some_and(|bare| contains(generated::TS_STDLIB, bare))
        }
        #[cfg(feature = "lang-typescript")]
        Vocab::TsBuiltin => contains(generated::TS_BUILTINS, value),
        #[cfg(feature = "lang-typescript")]
        Vocab::TsBuiltinType => contains(generated::TS_BUILTIN_TYPES, value),
        #[cfg(feature = "lang-typescript")]
        Vocab::TsDomGlobal => contains(generated::TS_DOM_GLOBALS, value),
        #[cfg(feature = "lang-go")]
        Vocab::GoStdlib => contains(generated::GO_STDLIB, value),
        #[cfg(feature = "lang-go")]
        Vocab::GoBuiltin => contains(generated::GO_BUILTINS, value),
        #[cfg(feature = "lang-rust")]
        Vocab::RustStdlib => contains(generated::RUST_STDLIB, value),
        #[cfg(feature = "lang-rust")]
        Vocab::RustBuiltin => contains(generated::RUST_BUILTINS, value),
        #[cfg(feature = "lang-bash")]
        Vocab::BashBuiltin => contains(generated::BASH_BUILTINS, value),
    }
}

/// Reports whether `member` is a builtin or stdlib member on `receiver` in `vocab`.
pub(crate) fn has_member(vocab: MemberVocab, receiver: &str, member: &str) -> bool {
    let _ = (receiver, member);
    match vocab {
        #[cfg(feature = "lang-python")]
        MemberVocab::Python => member_contains(generated::PYTHON_MEMBERS, receiver, member),
        #[cfg(feature = "lang-rust")]
        MemberVocab::Rust => member_contains(generated::RUST_MEMBERS, receiver, member),
        #[cfg(feature = "lang-typescript")]
        MemberVocab::TypeScript => member_contains(generated::TS_MEMBERS, receiver, member),
        #[cfg(feature = "lang-html")]
        MemberVocab::TemplateFilter => {
            member_contains(generated::TEMPLATE_FILTERS, receiver, member)
        }
    }
}

/// Reports whether the Python vocabulary enumerates the members of class `receiver`.
pub(crate) fn has_python_members(receiver: &str) -> bool {
    #[cfg(feature = "lang-python")]
    let table = generated::PYTHON_MEMBERS;
    #[cfg(not(feature = "lang-python"))]
    let table: &[(&str, &[&str])] = &[];
    table
        .binary_search_by_key(&receiver, |(key, _)| key)
        .is_ok()
}

/// Resolves a canonical class name for `(module, name)` in `vocab`.
pub(crate) fn resolve_class(vocab: ClassVocab, module: &str, name: &str) -> Option<&'static str> {
    #[cfg(feature = "lang-python")]
    {
        match vocab {
            ClassVocab::PythonClass => {
                lookup_triple(generated::PYTHON_STDLIB_CLASSES, module, name)
            }
            ClassVocab::PythonFactory => {
                lookup_triple(generated::PYTHON_STDLIB_FACTORIES, module, name)
            }
        }
    }
    #[cfg(not(feature = "lang-python"))]
    {
        let _ = (vocab, module, name);
        None
    }
}

#[cfg(all(test, feature = "lang-python"))]
mod tests {
    use super::{resolve_class, ClassVocab};

    #[test]
    fn python_stdlib_class_and_factory_lookups() {
        assert_eq!(
            resolve_class(ClassVocab::PythonClass, "dataclasses", "dataclass"),
            None
        );
        assert_eq!(
            resolve_class(ClassVocab::PythonFactory, "dataclasses", "make_dataclass"),
            Some("type")
        );
        assert_eq!(
            resolve_class(ClassVocab::PythonFactory, "collections", "namedtuple"),
            Some("tuple")
        );
        assert_eq!(
            resolve_class(ClassVocab::PythonFactory, "dataclasses", "no_such_factory"),
            None
        );
        assert_eq!(
            resolve_class(ClassVocab::PythonClass, "collections", "no_such_class"),
            None
        );
    }
}
