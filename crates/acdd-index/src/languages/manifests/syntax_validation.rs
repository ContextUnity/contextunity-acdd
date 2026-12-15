use super::activation::ActivationCondition;
use super::projections::Api;
use super::syntax::{
    is_ident_like, key_identifier, normal_relative_dir, uppercase_methods, valid_rust_mod,
    valid_rust_mods, AttributeRegistrationKind, FactoryShape, SyntaxOperation, SyntaxRule,
};
use crate::models::tags::LanguageId;
use anyhow::Context;
use anyhow::{ensure, Result};

impl SyntaxRule {
    pub(in super::super) fn validate(&self) -> Result<()> {
        self.validate_display()?;
        ensure!(
            self.package_family.as_deref().is_none_or(|family| {
                crate::languages::types::Ecosystem::from_family(family).is_some()
            }),
            "invalid syntax package family"
        );
        ensure!(
            !self.id.trim().is_empty(),
            "syntax rule id must be nonempty"
        );
        let lang = LanguageId::parse(&self.language).context("unsupported manifest language")?;
        ensure!(
            crate::languages::types::LanguageFamily::of_language(lang.as_str()).is_some(),
            "unsupported syntax language"
        );
        ActivationCondition::validate_slice(&self.activation)?;
        let strings = self.validate_operation(lang)?;
        ensure!(
            strings
                .into_iter()
                .all(|value| !value.is_empty() && !value.chars().any(char::is_whitespace)),
            "syntax identities must be nonempty identifier paths"
        );
        Ok(())
    }

    fn validate_display(&self) -> Result<()> {
        for label in [
            &self.display.builtin,
            &self.display.autoimport,
            &self.display.library,
            &self.display.component,
        ]
        .into_iter()
        .flatten()
        {
            ensure!(
                !label.is_empty() && label.len() <= 128 && !label.chars().any(char::is_control),
                "invalid syntax display label"
            );
        }
        ensure!(
            self.display.builtin.is_none()
                || matches!(
                    self.operation,
                    SyntaxOperation::ImplicitBuiltins { .. }
                        | SyntaxOperation::ImplicitReceivers { .. }
                        | SyntaxOperation::TemplateSymbols { .. }
                        | SyntaxOperation::ComponentMacros { .. }
                ),
            "builtin display requires symbol operation"
        );
        ensure!(
            self.display.autoimport.is_none() && self.display.component.is_none()
                || matches!(self.operation, SyntaxOperation::ComponentEnvironment { .. }),
            "component display requires component operation"
        );
        ensure!(
            self.display.library.is_none()
                || matches!(self.operation, SyntaxOperation::TemplateSymbols { .. }),
            "library display requires template symbols"
        );
        Ok(())
    }

    fn validate_operation(&self, lang: LanguageId) -> Result<Vec<&str>> {
        if let Some(res) = self.validate_route_and_component(lang) {
            return res;
        }
        if let Some(res) = self.validate_python_and_rust(lang) {
            return res;
        }
        if let Some(res) = self.validate_receiver_and_implicit(lang) {
            return res;
        }
        if let Some(res) = self.validate_template_and_html(lang) {
            return res;
        }
        unreachable!("all SyntaxOperation variants handled")
    }

    fn validate_route_and_component(&self, lang: LanguageId) -> Option<Result<Vec<&str>>> {
        let res: Result<Vec<&str>> = match &self.operation {
            SyntaxOperation::FileRoute {
                directory,
                extension,
                index,
                method,
            } => (|| {
                ensure!(
                    lang == LanguageId::Vue
                        && directory.strip_suffix('/').is_some_and(
                            crate::languages::manifests::semantic::normal_relative_path
                        )
                        && extension.starts_with('.')
                        && extension.len() > 1
                        && extension[1..].chars().all(|c| c.is_ascii_alphanumeric())
                        && key_identifier(index)
                        && method == "GET",
                    "invalid file route projection"
                );
                Ok(vec![])
            })(),
            SyntaxOperation::FactoryMembers {
                callee,
                argument,
                shape,
                configured_module,
                state_member,
                actions_member,
            } => (|| {
                ensure!(
                    matches!(lang, LanguageId::Javascript | LanguageId::Typescript)
                        && (matches!(callee, Api::Imported { .. })
                            || (matches!(callee, Api::Global { .. })
                                && configured_module.is_some()))
                        && *argument < 32
                        && match shape {
                            FactoryShape::Options => {
                                state_member != actions_member
                                    && crate::languages::manifests::projections::identifier(
                                        state_member,
                                        true,
                                    )
                                    && crate::languages::manifests::projections::identifier(
                                        actions_member,
                                        true,
                                    )
                            }
                            FactoryShape::SetupReturn => {
                                state_member.is_empty() && actions_member.is_empty()
                            }
                        }
                        && configured_module.as_ref().is_none_or(|name| {
                            !name.is_empty()
                                && name.len() <= 256
                                && !name.chars().any(char::is_whitespace)
                        }),
                    "invalid factory members projection"
                );
                callee.validate(lang)?;
                Ok(vec![])
            })(),
            SyntaxOperation::NamedBinding { domain, binding } => (|| {
                ensure!(key_identifier(domain), "invalid named binding domain");
                binding.validate(lang)?;
                Ok(vec![])
            })(),
            SyntaxOperation::ComponentEnvironment {
                package,
                config_file,
                config_callee,
                enabled_key,
                modules_key,
                directory,
                extension,
                virtual_module,
                autoimports,
                builtins,
                modules,
                callable_imports,
            } => (|| {
                ensure!(
                    matches!(lang, LanguageId::Typescript | LanguageId::Javascript),
                    "invalid component environment language"
                );
                ensure!(
                    !config_file.contains('/')
                        && normal_relative_dir(directory)
                        && extension.starts_with('.')
                        && !extension.contains('/'),
                    "invalid component environment paths"
                );
                for module in modules.values() {
                    module.validate()?;
                }
                if let Some(imports) = callable_imports {
                    imports.validate()?;
                }
                Ok([
                    package,
                    config_file,
                    config_callee,
                    enabled_key,
                    modules_key,
                    directory,
                    extension,
                    virtual_module,
                ]
                .into_iter()
                .map(String::as_str)
                .chain(
                    autoimports
                        .iter()
                        .chain(builtins)
                        .chain(modules.keys())
                        .map(String::as_str),
                )
                .collect())
            })(),
            SyntaxOperation::RouteObject {
                collection,
                path_key,
                handler_key,
                method,
            } => (|| {
                ensure!(
                    matches!(lang, LanguageId::Javascript | LanguageId::Typescript),
                    "invalid route object language"
                );
                Ok(vec![collection.as_str(), path_key, handler_key, method])
            })(),
            SyntaxOperation::HttpClientCall {
                callee,
                receivers,
                methods,
                default_method,
                url_key,
                method_key,
                relative_prefixes,
                target_context,
            } => (|| {
                if let Some(context) = target_context {
                    context.validate()?;
                }
                ensure!(
                    !callee.is_empty() || !receivers.is_empty(),
                    "HTTP client needs a callee or receivers"
                );
                ensure!(
                    uppercase_methods(
                        methods
                            .values()
                            .map(String::as_str)
                            .chain([default_method.as_str()])
                    ),
                    "invalid client method"
                );
                ensure!(
                    matches!(
                        lang,
                        LanguageId::Python | LanguageId::Typescript | LanguageId::Javascript
                    ) && !relative_prefixes.is_empty(),
                    "invalid HTTP client language or URL prefixes"
                );
                Ok(receivers
                    .iter()
                    .chain(methods.keys())
                    .chain([url_key, method_key])
                    .chain(relative_prefixes.iter())
                    .chain((!callee.is_empty()).then_some(callee))
                    .map(String::as_str)
                    .collect())
            })(),
            SyntaxOperation::ComponentMacros {
                props,
                emits,
                slots,
                markers,
            } => (|| {
                ensure!(lang == LanguageId::Vue, "invalid component macros language");
                let names: Vec<_> = [props, emits, slots].into_iter().chain(markers).collect();
                ensure!(
                    names.iter().all(|name| {
                        !name.is_empty()
                            && name
                                .chars()
                                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '$'))
                    }) && names
                        .iter()
                        .collect::<std::collections::BTreeSet<_>>()
                        .len()
                        == names.len(),
                    "invalid or ambiguous macro identities"
                );
                Ok(names.into_iter().map(String::as_str).collect())
            })(),
            SyntaxOperation::ComponentOptions {
                module,
                export,
                components_key,
            } => (|| {
                ensure!(
                    lang == LanguageId::Vue,
                    "invalid component options language"
                );
                Ok(vec![module.as_str(), export, components_key])
            })(),
            _ => return None,
        };
        Some(res)
    }

    fn validate_python_and_rust(&self, lang: LanguageId) -> Option<Result<Vec<&str>>> {
        let res: Result<Vec<&str>> = match &self.operation {
            SyntaxOperation::RenderContext {
                package,
                module,
                export,
                target_argument,
                context_argument,
                argument_count,
            } => (|| {
                ensure!(
                    lang == LanguageId::Python
                        && *argument_count <= 32
                        && target_argument < argument_count
                        && context_argument < argument_count
                        && target_argument != context_argument,
                    "invalid render context operation"
                );
                Ok(vec![package.as_str(), module, export])
            })(),
            SyntaxOperation::NamedRouteCall {
                module,
                export,
                argument,
                expression_prefix,
            } => (|| {
                ensure!(
                    lang == LanguageId::Python && *argument < 32,
                    "invalid named route operation"
                );
                Ok(vec![module.as_str(), export, expression_prefix])
            })(),
            SyntaxOperation::ReceiverRegistration {
                module,
                constructors,
                member,
                path_argument,
                handler_argument,
                name_keyword,
            } => (|| {
                ensure!(
                    lang == LanguageId::Python
                        && !constructors.is_empty()
                        && *path_argument < 32
                        && *handler_argument < 32
                        && path_argument != handler_argument,
                    "invalid receiver registration operation"
                );
                Ok(std::iter::once(module.as_str())
                    .chain(constructors.iter().map(String::as_str))
                    .chain([member.as_str(), name_keyword.as_str()])
                    .collect())
            })(),
            SyntaxOperation::DecoratedRegistration {
                modules,
                constructor,
                member,
                name_keyword,
                provider,
                ..
            } => (|| {
                ensure!(
                    lang == LanguageId::Python && !modules.is_empty(),
                    "invalid decorated registration operation"
                );
                Ok(modules
                    .iter()
                    .map(String::as_str)
                    .chain([
                        constructor.as_str(),
                        member.as_str(),
                        name_keyword.as_str(),
                        provider.as_str(),
                    ])
                    .collect())
            })(),
            SyntaxOperation::ClassMethodRegistration {
                module,
                base,
                member,
                provider,
            } => (|| {
                ensure!(
                    lang == LanguageId::Python && key_identifier(base) && key_identifier(member),
                    "invalid class method registration"
                );
                Ok(vec![module.as_str(), base, member, provider])
            })(),
            SyntaxOperation::TestRunner { modules, members } => (|| {
                ensure!(
                    matches!(lang, LanguageId::Javascript | LanguageId::Typescript)
                        && !modules.is_empty()
                        && modules.len() <= 128
                        && !members.is_empty()
                        && members.len() <= 128
                        && members.iter().all(|member| key_identifier(member)),
                    "invalid test runner operation"
                );
                Ok(modules.iter().chain(members).map(String::as_str).collect())
            })(),
            SyntaxOperation::CommandDispatch {
                module,
                field_attribute,
                field_marker,
                parser_derive,
                subcommand_derive,
                parse_method,
            } => (|| {
                ensure!(
                    lang == LanguageId::Rust
                        && [
                            module,
                            field_attribute,
                            field_marker,
                            parser_derive,
                            subcommand_derive,
                            parse_method
                        ]
                        .iter()
                        .all(|value| key_identifier(value)),
                    "invalid command dispatch operation"
                );
                Ok(vec![
                    module.as_str(),
                    field_attribute,
                    field_marker,
                    parser_derive,
                    subcommand_derive,
                    parse_method,
                ])
            })(),
            SyntaxOperation::AttributeRegistration {
                modules,
                attributes,
                provider,
                category,
                name_key,
                path_argument,
                method_key,
            } => (|| {
                ensure!(
                    lang == LanguageId::Rust
                        && valid_rust_mods(modules, 32)
                        && !attributes.is_empty()
                        && attributes.len() <= 64
                        && attributes.keys().all(|k| key_identifier(k))
                        && (*category != AttributeRegistrationKind::Route
                            || uppercase_methods(attributes.values().map(String::as_str)))
                        && name_key.as_deref().is_none_or(key_identifier)
                        && method_key.as_deref().is_none_or(key_identifier)
                        && path_argument.is_none_or(|arg| arg <= 8),
                    "invalid attribute registration operation"
                );
                Ok(std::iter::once(provider.as_str())
                    .chain(
                        modules
                            .iter()
                            .chain(attributes.keys())
                            .chain(attributes.values())
                            .map(String::as_str),
                    )
                    .chain(name_key.as_deref())
                    .chain(method_key.as_deref())
                    .collect())
            })(),
            SyntaxOperation::RouteBuilderCall {
                module,
                builders,
                builder_constructors,
                builder_factories,
                chain_methods,
                route_method,
                path_argument,
                handler_argument,
                handler_modules,
                handler_methods,
                to_method,
                provider,
            } => (|| {
                ensure!(
                    lang == LanguageId::Rust
                        && valid_rust_mod(module)
                        && !builders.is_empty()
                        && builders.len() <= 32
                        && builders.iter().all(|b| key_identifier(b))
                        && !builder_constructors.is_empty()
                        && builder_constructors.len() <= 32
                        && builder_constructors.iter().all(|c| key_identifier(c))
                        && builder_factories.len() <= 32
                        && builder_factories
                            .iter()
                            .all(|f| f.contains("::") && valid_rust_mod(f))
                        && chain_methods.len() <= 64
                        && chain_methods.iter().all(|c| key_identifier(c))
                        && key_identifier(route_method)
                        && *path_argument <= 8
                        && *handler_argument <= 8
                        && path_argument != handler_argument
                        && valid_rust_mods(handler_modules, 32)
                        && !handler_methods.is_empty()
                        && handler_methods.len() <= 64
                        && handler_methods.keys().all(|k| key_identifier(k))
                        && uppercase_methods(handler_methods.values().map(String::as_str))
                        && to_method.as_deref().is_none_or(key_identifier),
                    "invalid route builder call operation"
                );
                Ok([module.as_str(), route_method.as_str(), provider.as_str()]
                    .into_iter()
                    .chain(
                        builders
                            .iter()
                            .chain(builder_constructors.iter())
                            .chain(builder_factories.iter())
                            .chain(chain_methods.iter())
                            .chain(handler_modules.iter())
                            .chain(handler_methods.keys())
                            .chain(handler_methods.values())
                            .map(String::as_str),
                    )
                    .chain(to_method.as_deref())
                    .collect())
            })(),
            SyntaxOperation::TemplateLoader {
                package,
                module,
                environment,
                loader,
                loader_keyword,
            } => (|| {
                ensure!(
                    lang == LanguageId::Python,
                    "invalid template loader language"
                );
                Ok(vec![
                    package.as_str(),
                    module,
                    environment,
                    loader,
                    loader_keyword,
                ])
            })(),
            SyntaxOperation::TemplateLibrary {
                directory,
                module,
                constructor,
                members,
                name_keyword,
            } => (|| {
                ensure!(
                    lang == LanguageId::Python
                        && !members.is_empty()
                        && members
                            .values()
                            .all(|kind| matches!(kind.as_str(), "tag" | "filter")),
                    "invalid template library operation"
                );
                ensure!(
                    normal_relative_dir(directory),
                    "invalid template library directory"
                );
                Ok(std::iter::once(directory.as_str())
                    .chain([module.as_str(), constructor.as_str(), name_keyword.as_str()])
                    .chain(members.keys().map(String::as_str))
                    .collect())
            })(),
            _ => return None,
        };
        Some(res)
    }

    fn validate_receiver_and_implicit(&self, lang: LanguageId) -> Option<Result<Vec<&str>>> {
        let res: Result<Vec<&str>> = match &self.operation {
            SyntaxOperation::ReceiverType { receiver } => (|| {
                ensure!(
                    receiver.argument_factories.len() <= 1,
                    "receiver permits one argument factory"
                );
                ensure!(
                    receiver.member_returns.len() <= 256 && receiver.call_returns.len() <= 256,
                    "receiver type permits at most 256 member_returns and 256 call_returns"
                );
                for factory in &receiver.argument_factories {
                    factory.validate(lang)?;
                }
                ensure!(
                    matches!(
                        lang,
                        LanguageId::Python
                            | LanguageId::Typescript
                            | LanguageId::Javascript
                            | LanguageId::Vue
                    ) && receiver.module.is_some() == receiver.export.is_some(),
                    "invalid receiver type operation"
                );
                Ok(std::iter::once(receiver.name.as_str())
                    .chain(
                        receiver
                            .module
                            .iter()
                            .chain(receiver.export.iter())
                            .chain(receiver.members.iter())
                            .chain(receiver.properties.keys())
                            .chain(receiver.properties.values())
                            .chain(receiver.member_returns.keys())
                            .chain(receiver.call_returns.keys())
                            .chain(receiver.callback_callees.iter())
                            .map(String::as_str),
                    )
                    .collect())
            })(),
            SyntaxOperation::ImplicitBuiltins { names } => (|| {
                ensure!(!names.is_empty(), "implicit builtin names must be nonempty");
                Ok(names.iter().map(String::as_str).collect())
            })(),
            SyntaxOperation::ImplicitReceivers { names } => (|| {
                ensure!(
                    matches!(lang, LanguageId::Javascript | LanguageId::Typescript)
                        && !names.is_empty()
                        && names.iter().all(|name| {
                            !name.is_empty()
                                && name.len() <= 256
                                && !name.chars().any(|ch| ch.is_whitespace() || ch.is_control())
                        })
                        && names
                            .iter()
                            .collect::<std::collections::BTreeSet<_>>()
                            .len()
                            == names.len(),
                    "invalid implicit receivers language"
                );
                Ok(names.iter().map(String::as_str).collect())
            })(),
            SyntaxOperation::ObjectFactory {
                callees,
                unshadowed_globals,
            } => (|| {
                ensure!(
                    lang == LanguageId::Javascript && !callees.is_empty(),
                    "invalid object factory operation"
                );
                Ok(callees
                    .iter()
                    .chain(unshadowed_globals)
                    .map(String::as_str)
                    .collect())
            })(),
            _ => return None,
        };
        Some(res)
    }

    fn validate_template_and_html(&self, lang: LanguageId) -> Option<Result<Vec<&str>>> {
        let res: Result<Vec<&str>> = match &self.operation {
            SyntaxOperation::TemplateNamedRoute {
                tag,
                expression_prefix,
            } => (|| {
                ensure!(lang == LanguageId::Html, "invalid template tag language");
                Ok(vec![tag.as_str(), expression_prefix])
            })(),
            SyntaxOperation::TemplateDialect { dialect } => (|| {
                ensure!(
                    lang == LanguageId::Html,
                    "invalid template dialect language"
                );
                ensure!(
                    normal_relative_dir(&dialect.directory),
                    "invalid template root directory"
                );
                Ok([
                    &dialect.directory,
                    &dialect.assignment,
                    &dialect.function,
                    &dialect.import,
                    &dialect.from,
                    &dialect.alias,
                    &dialect.load,
                    &dialect.include,
                    &dialect.extends,
                ]
                .into_iter()
                .chain(dialect.scope_open.iter())
                .chain(dialect.scope_close.iter())
                .map(String::as_str)
                .collect())
            })(),
            SyntaxOperation::TemplateSymbols {
                tags,
                filters,
                libraries,
                library_routes,
                ..
            } => (|| {
                ensure!(
                    lang == LanguageId::Html,
                    "invalid template symbols language"
                );
                let valid_names =
                    tags.iter().chain(filters).chain(libraries).all(|name| {
                        crate::languages::manifests::projections::identifier(name, false)
                    });
                ensure!(
                    valid_names
                        && tags.len() <= 512
                        && filters.len() <= 512
                        && libraries.len() <= 128
                        && library_routes.len() <= 128
                        && tags.iter().collect::<std::collections::BTreeSet<_>>().len()
                            == tags.len()
                        && filters
                            .iter()
                            .collect::<std::collections::BTreeSet<_>>()
                            .len()
                            == filters.len()
                        && libraries
                            .iter()
                            .collect::<std::collections::BTreeSet<_>>()
                            .len()
                            == libraries.len()
                        && library_routes.iter().all(|(tag, library)| {
                            crate::languages::manifests::projections::identifier(tag, false)
                                && crate::languages::manifests::projections::identifier(
                                    library, false,
                                )
                        }),
                    "invalid template symbol declarations"
                );
                Ok(tags
                    .iter()
                    .chain(filters)
                    .chain(libraries)
                    .chain(library_routes.keys())
                    .chain(library_routes.values())
                    .map(String::as_str)
                    .collect())
            })(),
            SyntaxOperation::HtmlScriptAttributes {
                event_prefixes,
                object_attribute,
                event_scope,
                object_scope,
            } => (|| {
                ensure!(
                    lang == LanguageId::Html && !event_prefixes.is_empty(),
                    "invalid HTML script attributes"
                );
                Ok(event_prefixes
                    .iter()
                    .map(String::as_str)
                    .chain([
                        object_attribute.as_str(),
                        event_scope.as_str(),
                        object_scope.as_str(),
                    ])
                    .collect())
            })(),
            SyntaxOperation::HtmlRequestAttributes {
                request_node,
                context_node,
                namespace,
                context_label,
                prefixes,
                methods,
                contexts,
                values,
                value_dynamic_prefixes,
            } => (|| {
                ensure!(
                    lang == LanguageId::Html && !prefixes.is_empty() && !methods.is_empty(),
                    "invalid HTML request operation"
                );
                ensure!(
                    values.is_some() || value_dynamic_prefixes.is_empty(),
                    "HTML request value prefixes require a values attribute"
                );
                ensure!(
                    request_node != context_node
                        && [request_node, context_node, namespace]
                            .into_iter()
                            .all(|value| is_ident_like(value)),
                    "invalid HTML node role mapping"
                );
                ensure!(
                    !context_label.trim().is_empty()
                        && context_label.len() <= 128
                        && !context_label.contains(['\n', '\r']),
                    "invalid HTML context label"
                );
                ensure!(
                    uppercase_methods(methods.values().map(String::as_str)),
                    "invalid request method"
                );
                Ok(prefixes
                    .iter()
                    .chain(methods.keys())
                    .chain(contexts)
                    .chain(values.iter())
                    .chain(value_dynamic_prefixes)
                    .map(String::as_str)
                    .collect())
            })(),
            _ => return None,
        };
        Some(res)
    }
}
