use crate::ast::relations;
use crate::ast::syntax::{text, ScopeBindings};
use crate::languages::context::FileContext;
use crate::languages::profile::language_profile::LanguageProfile;
use crate::languages::support as syntax;
use crate::languages::support::c_family;
use crate::languages::types::{
    BindingGrammarSpec, BindingLhsRule, BindingRule, CallForm, DeclarationRole, ImportPath,
    LanguageFamily, MetricsGrammarSpec, SymbolMetadata, SyntaxContext, SyntaxGrammarSpec,
    ValuePairSyntax, ValuePositionSyntax, ValueSlotSyntax, ValueWrapperSyntax,
};
use crate::models::{Facts, Node};
use tree_sitter::Node as Syntax;

/// C++ standard library headers a C++ file includes beyond the C standard headers.
const CPP_STDLIB_HEADERS: &[&str] = &[
    "algorithm",
    "any",
    "array",
    "atomic",
    "bitset",
    "cassert",
    "cctype",
    "cerrno",
    "cfloat",
    "chrono",
    "cinttypes",
    "climits",
    "cmath",
    "condition_variable",
    "cstddef",
    "cstdint",
    "cstdio",
    "cstdlib",
    "cstring",
    "ctime",
    "deque",
    "exception",
    "filesystem",
    "format",
    "forward_list",
    "fstream",
    "functional",
    "future",
    "initializer_list",
    "iomanip",
    "ios",
    "iosfwd",
    "iostream",
    "istream",
    "iterator",
    "limits",
    "list",
    "map",
    "memory",
    "mutex",
    "new",
    "numeric",
    "optional",
    "ostream",
    "queue",
    "random",
    "ranges",
    "ratio",
    "regex",
    "set",
    "shared_mutex",
    "span",
    "sstream",
    "stack",
    "stdexcept",
    "streambuf",
    "string",
    "string_view",
    "system_error",
    "thread",
    "tuple",
    "type_traits",
    "typeindex",
    "typeinfo",
    "unordered_map",
    "unordered_set",
    "utility",
    "variant",
    "vector",
];
struct Cpp;
static CPP: Cpp = Cpp;

static SPEC: SyntaxGrammarSpec = SyntaxGrammarSpec {
    declaration_roles: &[
        ("class_specifier", DeclarationRole::Class),
        ("struct_specifier", DeclarationRole::Struct),
        ("union_specifier", DeclarationRole::Struct),
        ("enum_specifier", DeclarationRole::Enum),
        ("namespace_definition", DeclarationRole::Namespace),
        ("type_definition", DeclarationRole::Type),
        ("function_definition", DeclarationRole::Function),
        ("field_declaration", DeclarationRole::Method),
    ],
    references: &["call_expression", "new_expression"],
    call_forms: &[
        ("call_expression", CallForm::Direct),
        ("new_expression", CallForm::Constructor),
    ],
    scopes: &[
        "translation_unit",
        "namespace_definition",
        "class_specifier",
        "struct_specifier",
        "function_definition",
    ],
    imports: &["preproc_include"],
    comments: &["comment"],
    typed_bindings: &[
        "parameter_declaration",
        "optional_parameter_declaration",
        "init_declarator",
        "declaration",
    ],
    assignments: &["assignment_expression"],
    constructors: &["new_expression"],
    member_calls: &["call_expression"],
    heritage: &["base_class_clause"],
    conditionals: &[
        "if_statement",
        "for_statement",
        "for_range_loop",
        "while_statement",
        "do_statement",
        "switch_statement",
        "try_statement",
        "catch_clause",
    ],
    call_syntax: &[crate::languages::types::CallSyntax::new(
        "call_expression",
        "function",
        "arguments",
    )],
    callee_wrappers: &[("template_function", "name")],
    pattern_wrappers: &["translation_unit"],
    expression_wrappers: &["expression_statement"],
    signature_bodies: &["compound_statement"],
    metrics: Some(&CPP_METRICS),
    bindings: Some(&CPP_BINDINGS),
    value_position: Some(&CPP_VALUE_POSITION),
    ..SyntaxGrammarSpec::DEFAULT
};

static CPP_VALUE_POSITION: ValuePositionSyntax = ValuePositionSyntax {
    identifiers: &["identifier"],
    qualified: &["qualified_identifier", "field_expression"],
    containers: &["initializer_list"],
    pairs: &[ValuePairSyntax::new("initializer_pair", "value")],
    struct_bodies: &[ValueSlotSyntax::new("compound_literal_expression", "value")],
    value_slots: &[
        ValueSlotSyntax::new("init_declarator", "value"),
        ValueSlotSyntax::new("field_declaration", "default_value"),
        ValueSlotSyntax::last("field_initializer", 2),
        ValueSlotSyntax::new("assignment_expression", "right"),
        ValueSlotSyntax::new("return_statement", ""),
    ],
    wrappers: &[
        ValueWrapperSyntax::all("parenthesized_expression"),
        ValueWrapperSyntax::all("argument_list"),
        ValueWrapperSyntax::fields("conditional_expression", &["consequence", "alternative"]),
        ValueWrapperSyntax::fields("pointer_expression", &["argument"]),
        ValueWrapperSyntax::fields("cast_expression", &["value"]),
        ValueWrapperSyntax::fields("template_function", &["name"]),
    ],
    calls: &[
        ValueSlotSyntax::new("call_expression", "arguments"),
        ValueSlotSyntax::new("new_expression", "arguments"),
    ],
    arg_wrappers: &[
        ValueSlotSyntax::new("parenthesized_expression", ""),
        ValueSlotSyntax::new("pointer_expression", "argument"),
        ValueSlotSyntax::new("cast_expression", "value"),
        ValueSlotSyntax::new("template_function", "name"),
    ],
    ignored_identifiers: &["this", "nullptr", "NULL", "true", "false"],
    ignored_prefixes: &["std::"],
    ..ValuePositionSyntax::DEFAULT
};

static CPP_METRICS: MetricsGrammarSpec = MetricsGrammarSpec {
    nested_decls: &["function_definition"],
    statement_containers: &["compound_statement", "case_statement", "declaration_list"],
    control_clauses: &["else_clause", "catch_clause"],
    ignored_stmts: &["case_statement"],
    case_headers: &["case_statement"],
    branch_and_nest: &[
        "for_statement",
        "while_statement",
        "do_statement",
        "switch_statement",
        "catch_clause",
        "conditional_expression",
    ],
    if_branches: &["if_statement"],
    else_clause: Some("else_clause"),
    logical_binary: &["binary_expression"],
    logical_ops: &["&&", "||", "and", "or"],
    labeled_jumps: &["break_statement", "continue_statement"],
    call_excludes: &["call_expression"],
    member_excludes: &["field_expression"],
    ident_normalize: Some("identifier"),
    string_skeletons: &["string_literal", "raw_string_literal", "char_literal"],
    ..MetricsGrammarSpec::DEFAULT
};

static CPP_BINDINGS: BindingGrammarSpec = BindingGrammarSpec {
    rules: &[
        ("identifier", BindingRule::Ident),
        ("parameter_declaration", BindingRule::Parameter),
        ("optional_parameter_declaration", BindingRule::Parameter),
        ("pointer_declarator", BindingRule::Field("declarator")),
        ("reference_declarator", BindingRule::Field("declarator")),
        ("array_declarator", BindingRule::Field("declarator")),
        ("function_declarator", BindingRule::Field("declarator")),
        ("init_declarator", BindingRule::Field("declarator")),
        ("parenthesized_declarator", BindingRule::FirstChild),
        ("parameter_list", BindingRule::Container),
    ],
    lhs: &[
        ("assignment_expression", BindingLhsRule::Field("left")),
        (
            "init_declarator",
            BindingLhsRule::Declarator {
                fallback_ident: false,
            },
        ),
    ],
    ..BindingGrammarSpec::DEFAULT
};

fn function_declarator(mut node: Syntax<'_>) -> Option<Syntax<'_>> {
    while let Some(inner) = node.child_by_field_name("declarator") {
        if inner.kind() == "function_declarator" {
            return Some(inner);
        }
        node = inner;
    }
    None
}

fn is_out_of_line_method(node: Syntax<'_>) -> bool {
    node.kind() == "function_definition"
        && !node
            .parent()
            .is_some_and(|p| p.kind() == "field_declaration_list")
        && node
            .child_by_field_name("declarator")
            .is_some_and(|declarator| {
                syntax::declarator(declarator).kind() == "qualified_identifier"
            })
}

/// The nested `qualified_identifier` chain of an out-of-line `a::B::name` definition, outermost
/// first; each link's `scope` is one qualifier segment and the last link's `name` is the leaf.
fn qualifier_chain(node: Syntax<'_>) -> Option<impl Iterator<Item = Syntax<'_>>> {
    let root = syntax::declarator(node.child_by_field_name("declarator")?);
    Some(std::iter::successors(Some(root), |link| {
        link.child_by_field_name("name")
            .filter(|name| name.kind() == "qualified_identifier")
    }))
}

/// Innermost qualifier (`B`) and leaf name (`name`) of an out-of-line `a::B::name` definition.
fn out_of_line_method_parts<'a>(node: Syntax<'_>, source: &'a str) -> Option<(&'a str, &'a str)> {
    if !is_out_of_line_method(node) {
        return None;
    }
    let link = qualifier_chain(node)?.last()?;
    let class_name = text(link.child_by_field_name("scope")?, source).trim();
    let method_name = text(link.child_by_field_name("name")?, source).trim();
    (!class_name.is_empty() && !method_name.is_empty()).then_some((class_name, method_name))
}

fn enclosing_class_name<'a>(node: Syntax<'_>, source: &'a str) -> Option<&'a str> {
    let class_node = node
        .parent()
        .filter(|p| p.kind() == "field_declaration_list")
        .and_then(|list| list.parent())
        .filter(|owner| matches!(owner.kind(), "class_specifier" | "struct_specifier"))?;
    class_node
        .child_by_field_name("name")
        .map(|n| text(n, source).trim())
        .filter(|name| !name.is_empty())
}

/// Scope-qualified names (`ns::Type`).
const CPP_TYPE_SYNTAX: crate::languages::types::TypeSyntax = crate::languages::types::TypeSyntax {
    separator: "::",
    ..crate::languages::types::DOTTED
};

impl LanguageProfile for Cpp {
    fn type_syntax(&self) -> &'static crate::languages::types::TypeSyntax {
        &CPP_TYPE_SYNTAX
    }
    fn id(&self) -> &'static str {
        "cpp"
    }
    fn flags(&self) -> crate::languages::profile::language_profile::ProfileFlags {
        use crate::languages::profile::language_profile::ProfileFlags as F;
        F::UNICODE_ESCAPES | F::OUT_OF_LINE_METHODS
    }
    #[rustfmt::skip]
    fn reserved_words(&self) -> &'static [&'static str] {
        &[
            "if", "else", "for", "while", "do", "break", "continue", "return", "switch", "case",
            "default", "class", "struct", "enum", "namespace", "using", "template", "typename",
            "const", "static", "public", "private", "protected", "virtual", "override", "new",
            "delete", "try", "catch", "throw", "void", "true", "false", "nullptr", "this",
        ]
    }
    fn manifest_filenames(&self) -> &'static [&'static str] {
        &["CMakeLists.txt", "meson.build"]
    }
    fn is_stdlib(&self, module: &str) -> bool {
        c_family::is_stdlib_header(module, CPP_STDLIB_HEADERS)
    }
    fn family(&self) -> LanguageFamily {
        LanguageFamily("cpp")
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["cpp", "cc", "cxx", "hpp", "hh", "hxx"]
    }
    fn grammar(&self, _path: &str) -> tree_sitter::Language {
        tree_sitter_cpp::LANGUAGE.into()
    }
    fn symbol_kind(&self, kind: &str) -> Option<&'static str> {
        match kind {
            "class_specifier" => Some("class"),
            "namespace_definition" => Some("namespace"),
            "field_declaration" => Some("method"),
            _ => c_family::symbol_kind(kind),
        }
    }
    fn symbol_name<'a>(&self, node: Syntax<'_>, source: &'a str) -> Option<&'a str> {
        out_of_line_method_parts(node, source)
            .map(|(_, method)| method)
            .or_else(|| c_family::symbol_name(node, source))
    }
    fn symbol(&self, node: Syntax<'_>) -> Option<&'static str> {
        match node.kind() {
            "class_specifier" => {
                if node.child_by_field_name("body").is_none()
                    && !node.parent().is_some_and(|p| {
                        p.kind() == "declaration" && p.child_by_field_name("declarator").is_none()
                    })
                {
                    None
                } else {
                    Some("class")
                }
            }
            "namespace_definition" => Some("namespace"),
            "function_definition" => {
                if node
                    .parent()
                    .is_some_and(|p| p.kind() == "field_declaration_list")
                    || is_out_of_line_method(node)
                {
                    Some("method")
                } else {
                    Some("function")
                }
            }
            "field_declaration" => (node
                .parent()
                .is_some_and(|p| p.kind() == "field_declaration_list")
                && function_declarator(node).is_some())
            .then_some("method"),
            _ => c_family::symbol(node),
        }
    }
    fn syntax_grammar_spec(&self) -> Option<&'static SyntaxGrammarSpec> {
        Some(&SPEC)
    }
    fn node_prefix(&self, _kind: &str) -> &'static str {
        "cpp"
    }
    fn normalize_import(&self, owner: &str, module: &str) -> Option<ImportPath> {
        c_family::include_path(owner, module)
    }
    fn class_scope(&self) -> bool {
        true
    }
    fn receiver(&self, name: &str, _owner: &Node) -> bool {
        name == "this"
    }
    fn bindings(&self, node: Syntax<'_>, source: &str) -> ScopeBindings {
        let mut bindings = c_family::bindings(self, node, source);
        let mut stack = vec![node];
        while let Some(current) = stack.pop() {
            if current != node && self.symbol(current).is_some() {
                continue;
            }
            if current.kind() == "expression_statement" {
                if let Some(names) = expression_declaration(current) {
                    for name in names {
                        let name = text(name, source).to_owned();
                        bindings.all.push(name.clone());
                        bindings.rebindings.push(name);
                    }
                }
            }
            let mut cursor = current.walk();
            stack.extend(current.named_children(&mut cursor));
        }
        bindings.all.sort();
        bindings.all.dedup();
        bindings.rebindings.sort();
        bindings.rebindings.dedup();
        bindings
    }
    fn extract_imports(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        c_family::include(ctx, facts);
    }
    fn extract_calls(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        ctx.creation_and_invocation_calls(facts, ("new_expression", "call_expression"));
    }
    fn extract_relations(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if let Some((class_name, _)) = out_of_line_method_parts(ctx.node, ctx.source) {
            relations::reference(facts, ctx.owner, class_name, "references", ctx.line());
        }
        if let Some(bases) = syntax::child(ctx.node, &["base_class_clause"]) {
            ctx.type_references(
                facts,
                bases,
                "inherits",
                &["access_specifier", "virtual"],
                SPEC.type_wrappers,
            );
        }
    }
    fn metadata(
        &self,
        node: Syntax<'_>,
        source: &str,
        _name: &str,
        _file: &FileContext,
    ) -> SymbolMetadata {
        if let Some((class_name, method_name)) = out_of_line_method_parts(node, source) {
            let owner = qualified_owner(node, source);
            // A namespace qualifier names a free function, which keeps namespace-scope access.
            if owner.is_some_and(|owner| owner.kind() == "namespace_definition") {
                return SymbolMetadata {
                    is_public: Some(true),
                    ..Default::default()
                };
            }
            return SymbolMetadata {
                receiver_name: Some("this".into()),
                receiver_type: Some(class_name.to_owned()),
                is_method: Some(true),
                is_public: owner
                    .map(|class| declared_member_is_public(node, class, source, method_name)),
                ..Default::default()
            };
        }
        // An inline member template sits in the class body as its `template_declaration` wrapper.
        let member = node
            .parent()
            .filter(|parent| parent.kind() == "template_declaration")
            .unwrap_or(node);
        let class_name = enclosing_class_name(member, source);
        let is_public = Some(class_name.is_none() || member_is_public(member, source));
        if node.kind() == "function_definition"
            || (node.kind() == "field_declaration" && function_declarator(node).is_some())
        {
            if let Some(class_name) = class_name {
                return SymbolMetadata {
                    receiver_name: Some("this".into()),
                    receiver_type: Some(class_name.to_owned()),
                    is_method: Some(true),
                    is_stub: node.kind() == "field_declaration",
                    is_public,
                    ..Default::default()
                };
            }
        }
        SymbolMetadata {
            is_public,
            ..Default::default()
        }
    }
}

/// Class-body member access: the nearest preceding `public:`/`protected:`/`private:` label,
/// else the owner default (`class` members are private, `struct`/`union` members public).
fn member_is_public(member: Syntax<'_>, source: &str) -> bool {
    std::iter::successors(member.prev_sibling(), |sibling| sibling.prev_sibling())
        .find(|sibling| sibling.kind() == "access_specifier")
        .map_or_else(
            || {
                member
                    .parent()
                    .and_then(|list| list.parent())
                    .is_none_or(|owner| owner.kind() != "class_specifier")
            },
            |label| text(label, source).trim() == "public",
        )
}

/// The same-file namespace or class body an out-of-line `a::B::name` qualifier names: a scope
/// named like the innermost segment whose enclosing named scopes match the outer segments.
fn qualified_owner<'t>(node: Syntax<'t>, source: &str) -> Option<Syntax<'t>> {
    let segments: Vec<&str> = qualifier_chain(node)?
        .map(|link| {
            link.child_by_field_name("scope")
                .map_or("", |s| text(s, source).trim())
        })
        .collect();
    let (owner, outer) = segments.split_last()?;
    // A C++17 `namespace a::b` contributes its ordered `::` segments.
    let scope_names = |scope: Syntax<'_>| -> Vec<&str> {
        matches!(
            scope.kind(),
            "namespace_definition" | "class_specifier" | "struct_specifier"
        )
        .then(|| scope.child_by_field_name("name"))
        .flatten()
        .map_or_else(Vec::new, |name| {
            text(name, source).split("::").map(str::trim).collect()
        })
    };
    let mut stack = vec![std::iter::successors(Some(node), |n| n.parent()).last()?];
    while let Some(current) = stack.pop() {
        let own = scope_names(current);
        if own.last() == Some(owner)
            && (current.kind() == "namespace_definition"
                || current.child_by_field_name("body").is_some())
        {
            let mut enclosing: Vec<&str> = std::iter::successors(current.parent(), |n| n.parent())
                .flat_map(|scope| scope_names(scope).into_iter().rev())
                .collect();
            enclosing.splice(0..0, own.iter().rev().skip(1).copied());
            if outer.iter().rev().eq(enclosing.iter().take(outer.len())) {
                return Some(current);
            }
        }
        if current.kind() != "compound_statement" {
            let mut cursor = current.walk();
            stack.extend(current.named_children(&mut cursor));
        }
    }
    None
}

/// Access of an out-of-line member definition from its same-named declarations in the class
/// body: the declaration with the same normalized parameter list, else public only when every
/// same-named declaration is public.
fn declared_member_is_public(
    definition: Syntax<'_>,
    class: Syntax<'_>,
    source: &str,
    method_name: &str,
) -> bool {
    // Normalized parameter list plus the trailing `const` qualifier.
    let parameters = |declaration: Syntax<'_>| {
        let function = function_declarator(declaration);
        let list = function
            .and_then(|function| function.child_by_field_name("parameters"))
            .map_or("", |parameters| text(parameters, source));
        let is_const = function.is_some_and(|function| {
            let mut cursor = function.walk();
            let found = function
                .named_children(&mut cursor)
                .any(|child| child.kind() == "type_qualifier" && text(child, source) == "const");
            found
        });
        (list.split_whitespace().collect::<Vec<_>>(), is_const)
    };
    let wanted = parameters(definition);
    let Some(body) = class.child_by_field_name("body") else {
        return false;
    };
    let mut cursor = body.walk();
    let declared: Vec<(bool, bool)> = body
        .named_children(&mut cursor)
        .filter_map(|member| {
            let declaration = match member.kind() {
                "template_declaration" => {
                    member.named_child(member.named_child_count().checked_sub(1)?)?
                }
                _ => member,
            };
            let name = syntax::declarator(declaration.child_by_field_name("declarator")?);
            (text(name, source).trim() == method_name).then(|| {
                (
                    parameters(declaration) == wanted,
                    member_is_public(member, source),
                )
            })
        })
        .collect();
    // Exact-signature ties fold conservatively: public only when every exact match is.
    let mut exact = declared.iter().filter(|(exact, _)| *exact).peekable();
    if exact.peek().is_some() {
        exact.all(|&(_, public)| public)
    } else {
        !declared.is_empty() && declared.iter().all(|&(_, public)| public)
    }
}

fn expression_declaration(statement: Syntax<'_>) -> Option<Vec<Syntax<'_>>> {
    let mut expressions = Vec::new();
    let mut stack = vec![statement.named_child(0)?];
    while let Some(node) = stack.pop() {
        if node.kind() == "comma_expression" {
            stack.push(node.child_by_field_name("right")?);
            stack.push(node.child_by_field_name("left")?);
        } else {
            expressions.push(node);
        }
    }
    expressions
        .into_iter()
        .enumerate()
        .map(|(index, node)| expression_pointer(node, index == 0))
        .collect()
}

fn expression_pointer(mut node: Syntax<'_>, first: bool) -> Option<Syntax<'_>> {
    if node.kind() == "assignment_expression" {
        if node.child_by_field_name("operator")?.kind() != "=" {
            return None;
        }
        node = node.child_by_field_name("left")?;
    }
    if node.kind() != "call_expression"
        || node.child_by_field_name("arguments")?.named_child_count() != 0
    {
        return None;
    }
    let function = node.child_by_field_name("function")?;
    let pointer = if first {
        if function.kind() != "call_expression"
            || function.child_by_field_name("function")?.kind() != "primitive_type"
        {
            return None;
        }
        let arguments = function.child_by_field_name("arguments")?;
        if arguments.named_child_count() != 1 {
            return None;
        }
        arguments.named_child(0)?
    } else {
        function
    };
    let pointer = unparenthesized(pointer)?;
    if pointer.kind() != "pointer_expression"
        || pointer.child_by_field_name("operator")?.kind() != "*"
    {
        return None;
    }
    let name = unparenthesized(pointer.child_by_field_name("argument")?)?;
    (name.kind() == "identifier").then_some(name)
}

fn unparenthesized(mut node: Syntax<'_>) -> Option<Syntax<'_>> {
    while node.kind() == "parenthesized_expression" {
        node = node.named_child(0)?;
    }
    Some(node)
}

/// Language profiles provided by this module.
pub(crate) static PROFILES: &[&dyn LanguageProfile] = &[&CPP];
