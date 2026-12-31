//! Core traits implemented by compiled language profiles.

mod dependency_classification;
pub(crate) use dependency_classification::{
    normalize_import_with_prefixes, normalize_prefix_namespace,
};
/// Syntax-extraction profile contract.
pub mod language_profile;
/// Visibility and dynamic-loading vocabulary.
pub mod visibility;
/// Generated language vocabulary SSOT lookups.
pub(crate) mod vocabularies;

use language_profile::LanguageProfile;

/// Import-state slot attached to a profile family during linking.
#[derive(Clone, Copy)]
pub(crate) enum ImportStateSlot {
    CommonJs,
    #[cfg(feature = "lang-rust")]
    RustForwarding,
}

pub(crate) type BeginVisitFn = for<'tree> fn(
    tree_sitter::Node<'tree>,
    &'tree str,
    Option<&crate::languages::types::CompiledSyntaxGrammar>,
    &crate::languages::context::LanguageContext,
    &mut crate::languages::routes::RouteContext,
    bool,
)
    -> Box<dyn language_profile::VisitHook<'tree> + 'tree>;

/// Static dispatch owners associated with a language profile id.
pub(crate) struct ProfileOwners {
    pub(crate) mutation_shape: Option<&'static crate::ast::mutation::MutationShape>,
    pub(crate) import_state: Option<ImportStateSlot>,
    pub(crate) embedded_extractor:
        Option<fn(&str, bool) -> Option<language_profile::EmbeddedExtractor>>,
    pub(crate) begin_visit: Option<BeginVisitFn>,
}

const GENERIC_OWNERS: ProfileOwners = ProfileOwners {
    mutation_shape: None,
    import_state: None,
    embedded_extractor: None,
    begin_visit: None,
};

/// Resolves the mutation shape, import-state slot, and traversal hooks owned by `id`.
pub(crate) fn profile_owners(id: &str) -> ProfileOwners {
    match id {
        #[cfg(feature = "lang-html")]
        "html" => ProfileOwners {
            embedded_extractor: Some(|_, _| {
                Some(crate::languages::markup::html::extract_typed_with_context)
            }),
            ..GENERIC_OWNERS
        },
        #[cfg(feature = "lang-python")]
        "python" => ProfileOwners {
            mutation_shape: Some(&crate::languages::programming::python::mutations::SHAPE),
            begin_visit: Some(crate::languages::programming::python::begin_visit),
            ..GENERIC_OWNERS
        },
        #[cfg(feature = "lang-rust")]
        "rust" => ProfileOwners {
            mutation_shape: Some(&crate::languages::programming::rust::mutations::SHAPE),
            import_state: Some(ImportStateSlot::RustForwarding),
            ..GENERIC_OWNERS
        },
        #[cfg(feature = "lang-typescript")]
        "typescript" | "javascript" => ProfileOwners {
            mutation_shape: Some(&crate::languages::programming::typescript::mutations::SHAPE),
            import_state: Some(ImportStateSlot::CommonJs),
            ..GENERIC_OWNERS
        },
        #[cfg(feature = "lang-vue")]
        "vue" => ProfileOwners {
            import_state: Some(ImportStateSlot::CommonJs),
            embedded_extractor: Some(|source, require_tags| {
                (!require_tags || source.contains("<script") || source.contains("<template"))
                    .then_some(crate::languages::markup::vue::extract_typed)
            }),
            ..GENERIC_OWNERS
        },
        _ => GENERIC_OWNERS,
    }
}

/// Returns the embedded-island extractor owned by `profile` for `source`, if any.
pub(crate) fn embedded_extractor(
    profile: &dyn LanguageProfile,
    source: &str,
    require_tags: bool,
) -> Option<language_profile::EmbeddedExtractor> {
    profile_owners(profile.id()).embedded_extractor?(source, require_tags)
}

/// Starts the optional single-pass visit hook owned by `profile`.
pub(crate) fn begin_visit<'tree>(
    profile: &dyn LanguageProfile,
    root: tree_sitter::Node<'tree>,
    source: &'tree str,
    syntax: Option<&crate::languages::types::CompiledSyntaxGrammar>,
    language_context: &crate::languages::context::LanguageContext,
    route_context: &mut crate::languages::routes::RouteContext,
    deferred: bool,
) -> Option<Box<dyn language_profile::VisitHook<'tree> + 'tree>> {
    Some(profile_owners(profile.id()).begin_visit?(
        root,
        source,
        syntax,
        language_context,
        route_context,
        deferred,
    ))
}

/// Distinct namespace families whose profiles declare manifest scope boundaries.
pub(crate) fn manifest_scope_families() -> Vec<crate::languages::types::LanguageFamily> {
    let mut families = Vec::new();
    for profile in crate::languages::profiles().filter(|profile| {
        profile
            .flags()
            .has(language_profile::ProfileFlags::MANIFEST_SCOPES)
    }) {
        let family = profile.family();
        if !families.contains(&family) {
            families.push(family);
        }
    }
    families
}

/// Namespace family of the profile hosting configured callable providers, if compiled.
pub(crate) fn callable_provider_family() -> Option<crate::languages::types::LanguageFamily> {
    crate::languages::profiles()
        .find(|profile| {
            profile
                .flags()
                .has(language_profile::ProfileFlags::CALLABLE_PROVIDERS)
        })
        .map(LanguageProfile::family)
}

/// Resolves a template reference target through the compiled template profile, if any.
pub(crate) fn resolve_template_target(
    owner: &str,
    symbol: &str,
    context: &crate::languages::context::LanguageContext,
) -> Option<String> {
    crate::languages::profiles()
        .find(|profile| {
            profile
                .flags()
                .has(language_profile::ProfileFlags::TEMPLATE_LANGUAGE)
        })
        .and_then(|profile| profile.resolve_template_target(owner, symbol, context))
}

/// Returns the mutation vocabulary owned by `profile`.
pub(crate) fn mutation_shape(
    profile: &dyn LanguageProfile,
) -> Option<&'static crate::ast::mutation::MutationShape> {
    profile_owners(profile.id()).mutation_shape
}
