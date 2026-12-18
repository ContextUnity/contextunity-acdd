use crate::linker::semantic_context::{Context, Imported};
use crate::linker::value_flow::types::{SemanticResolver, Symbol, SymbolRole, TypeTarget};
use crate::models::{Node, Reference};
use crate::semantic::types::primitives::SourcePosition;

pub(in crate::linker) fn canonical_pathlib_class(class: &str) -> Option<&'static str> {
    match class {
        "Path" => Some("pathlib.Path"),
        "PosixPath" => Some("pathlib.PosixPath"),
        "WindowsPath" => Some("pathlib.WindowsPath"),
        "PurePath" => Some("pathlib.PurePath"),
        "PurePosixPath" => Some("pathlib.PurePosixPath"),
        "PureWindowsPath" => Some("pathlib.PureWindowsPath"),
        _ => None,
    }
}

pub(in crate::linker) fn receiver_access(owner: &Node, head: &str) -> Option<(bool, bool)> {
    (owner.language == crate::models::tags::LanguageId::Python
        && matches!(head, "self" | "cls")
        && owner
            .detail_entry(crate::models::details::NodeDetailKey::RECEIVER_NAME)
            .as_str()
            == Some(head))
    .then_some((false, false))
}

fn external_stdlib_factory<'a>(
    context: &Context<'a>,
    owner: &'a Node,
    callee: &str,
    at: SourcePosition,
    (imported_module, import_line, reference_expr, member): (&str, usize, &str, &str),
) -> Option<TypeTarget<'a>> {
    let canonical = match (imported_module, reference_expr, member) {
        ("logging", "logging", "getLogger") | ("logging", "getLogger", "") => "logging.Logger",
        ("logging", "logging", "LoggerAdapter") | ("logging", "LoggerAdapter", "") => {
            "logging.LoggerAdapter"
        }
        ("sqlite3", "sqlite3", "connect") | ("sqlite3", "connect", "") => "sqlite3.Connection",
        ("pathlib", "pathlib", cls) | ("pathlib", cls, "") => canonical_pathlib_class(cls)?,
        _ => return None,
    };
    let Symbol::Type(TypeTarget::External {
        module,
        import_line: resolved_line,
    }) = context.resolve_symbol(owner, callee, at, SymbolRole::Callable)
    else {
        return None;
    };
    if (!matches!(module.as_str(), "logging" | "sqlite3" | "pathlib")
        && !module.starts_with("pathlib."))
        || import_line != resolved_line
    {
        return None;
    }
    Some(TypeTarget::Builtin(canonical.to_owned()))
}

fn external_configured_factory<'a>(
    context: &Context<'a>,
    owner: &'a Node,
    callee: &str,
    imported_module: &str,
    import_line: usize,
    exported: &str,
) -> Option<TypeTarget<'a>> {
    let mut receivers = context.receiver_types_for_path(&owner.path)?;
    let receiver = receivers.find(|receiver| {
        receiver.module.as_deref() == Some(imported_module)
            && receiver.export.as_deref() == Some(exported)
            && receiver
                .callback_callees
                .iter()
                .any(|allowed| allowed == callee || allowed.rsplit('.').next() == Some(exported))
    })?;
    let (pack, authority) = context.hierarchy_authority_for_base(&owner.path, &receiver.name)?;
    Some(TypeTarget::ConfiguredReceiver {
        authority,
        origin: Box::new(TypeTarget::External {
            module: imported_module.to_owned(),
            import_line,
        }),
        fallback: None,
        evidence: format!(
            "{}:{}:{}:{}",
            context.dependencies_digest(),
            owner.path,
            pack,
            receiver.name
        ),
    })
}

pub(in crate::linker) fn external_factory_result<'a>(
    context: &Context<'a>,
    owner: &'a Node,
    callee: &str,
    at: SourcePosition,
) -> Option<TypeTarget<'a>> {
    if owner.language != crate::models::tags::LanguageId::Python {
        return None;
    }
    let (head, member) = callee.split_once('.').unwrap_or((callee, ""));
    let mut scope = owner.qualname.as_str();
    loop {
        for node in context.nodes_in_path(scope, &owner.path) {
            let Some(import) = context.imported_alias(node, head) else {
                continue;
            };
            let Imported::External(imported_module, position, reference, safe) = import else {
                return None;
            };
            if *position > at {
                return None;
            }
            let stdlib_safe = imported_module == "pathlib"
                || (*safe && matches!(imported_module.as_str(), "logging" | "sqlite3"));
            if stdlib_safe {
                return external_stdlib_factory(
                    context,
                    owner,
                    callee,
                    at,
                    (
                        imported_module,
                        position.line,
                        &reference.expression,
                        member,
                    ),
                );
            }
            let exported = if reference.expression == *imported_module {
                member
            } else if member.is_empty() {
                reference.expression.as_str()
            } else {
                return None;
            };
            return external_configured_factory(
                context,
                owner,
                callee,
                imported_module,
                position.line,
                exported,
            );
        }
        scope = scope.rsplit_once('.')?.0;
    }
}

pub(in crate::linker) enum ExternalMemberOutcome {
    Supported(&'static str),
    Unsupported,
}

pub(in crate::linker) fn external_member(
    owner: &Node,
    module: &str,
    member: &str,
) -> Option<ExternalMemberOutcome> {
    if owner.language != crate::models::tags::LanguageId::Python {
        return None;
    }

    let origin = match module {
        "sqlite3.Cursor" | "sqlite3.Connection" => "builtin:sqlite3",
        "logging.Logger" => "builtin:logging.Logger",
        "logging.LoggerAdapter" => "builtin:logging.LoggerAdapter",
        _ if module.starts_with("pathlib.") => "builtin:pathlib",
        _ => return None,
    };

    Some(
        if crate::languages::by_id("python")
            .is_some_and(|profile| profile.builtin_member(module, member))
        {
            ExternalMemberOutcome::Supported(origin)
        } else {
            ExternalMemberOutcome::Unsupported
        },
    )
}

fn typing_nullable_generic(
    module: &str,
    reference: &Reference,
    member: &str,
) -> Option<&'static str> {
    if !matches!(module, "typing" | "typing_extensions") {
        return None;
    }
    match (reference.expression.as_str(), member) {
        ("Optional", "") => Some("Optional"),
        ("Union", "") => Some("Union"),
        (origin, "Optional") if origin == module => Some("Optional"),
        (origin, "Union") if origin == module => Some("Union"),
        _ => None,
    }
}

pub(in crate::linker) fn external_import_type<'a>(
    owner: &Node,
    module: &str,
    reference: &Reference,
    head: &str,
    member: &str,
    role: SymbolRole,
    import_line: usize,
) -> Option<Symbol<'a>> {
    if owner.language != crate::models::tags::LanguageId::Python {
        return None;
    }
    if matches!(role, SymbolRole::Constructor) {
        return Some(Symbol::Unknown);
    }

    let nullable = typing_nullable_generic(module, reference, member);
    let typing_callable = (reference.expression == "Callable" && member.is_empty())
        || (reference.expression == module && member == "Callable");
    if matches!(module, "typing" | "typing_extensions" | "collections.abc")
        && (nullable.is_some()
            || typing_callable
            || crate::languages::by_id("python").is_some_and(|profile| {
                profile.builtin_generic(head) || profile.builtin_member(head, "get")
            }))
    {
        return Some(Symbol::Type(TypeTarget::Builtin(
            nullable
                .unwrap_or(if typing_callable { "Callable" } else { head })
                .to_owned(),
        )));
    }

    resolve_external_stdlib_module(module, reference, head, member, role).map(|module| {
        Symbol::Type(TypeTarget::External {
            module,
            import_line,
        })
    })
}

fn resolve_external_stdlib_module(
    module: &str,
    reference: &Reference,
    head: &str,
    member: &str,
    role: SymbolRole,
) -> Option<String> {
    match module {
        "logging" => {
            if matches!(member, "Logger" | "LoggerAdapter") {
                Some(format!("logging.{member}"))
            } else if matches!(reference.expression.as_str(), "Logger" | "LoggerAdapter")
                && member.is_empty()
            {
                Some(format!("logging.{}", reference.expression))
            } else if matches!(head, "Logger" | "LoggerAdapter") {
                Some(format!("logging.{head}"))
            } else {
                None
            }
        }
        "pathlib" => {
            let class = if reference.expression == "pathlib" {
                member
            } else if member.is_empty() {
                reference.expression.as_str()
            } else {
                ""
            };
            canonical_pathlib_class(class).map(str::to_owned)
        }
        "sqlite3"
            if matches!(role, SymbolRole::Type)
                && ((reference.expression == "sqlite3"
                    && matches!(member, "Cursor" | "Connection"))
                    || (matches!(reference.expression.as_str(), "Cursor" | "Connection")
                        && member.is_empty())) =>
        {
            let class = if reference.expression == "sqlite3" {
                member
            } else {
                reference.expression.as_str()
            };
            Some(format!("sqlite3.{class}"))
        }
        _ => None,
    }
}

impl<'a> crate::linker::semantic_context::context::Context<'a> {
    pub(in crate::linker) fn python_super_member(
        &self,
        owner: &Node,
        member: &str,
    ) -> crate::linker::value_flow::Symbol<'a> {
        use crate::linker::value_flow::Symbol;
        if owner.language != crate::models::tags::LanguageId::Python
            || !owner
                .detail_get(crate::models::details::NodeDetailKey::RECEIVER_NAME)
                .and_then(|value| value.as_str())
                .is_some_and(|name| matches!(name, "self" | "cls"))
        {
            return Symbol::Unknown;
        }
        let Some((class_qual, _)) = owner.qualname.rsplit_once('.') else {
            return Symbol::Unknown;
        };
        let Some(class) = self
            .nodes_in_path(class_qual, &owner.path)
            .find(|node| node.kind == crate::models::tags::NodeKind::Class)
        else {
            return Symbol::Unknown;
        };
        let mut scope = owner.qualname.as_str();
        while !scope.is_empty() {
            if self.nodes_in_path(scope, &owner.path).any(|node| {
                node.binding_names().any(|name| name == "super")
                    || self.node_has_rebinding(node, "super")
                    || self.imported_alias(node, "super").is_some()
            }) {
                return Symbol::Unknown;
            }
            scope = scope.rsplit_once('.').map_or("", |(parent, _)| parent);
        }
        match self.lookup_language_member("python", class, member, true, owner) {
            crate::languages::profile::member_index::LanguageMemberResult::Local(node) => {
                Symbol::Callable(node)
            }
            _ => Symbol::Unknown,
        }
    }
}
