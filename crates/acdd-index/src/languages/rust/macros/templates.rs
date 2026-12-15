use super::derives::parse_derive_attribute_text;
use crate::ast::syntax::text;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tree_sitter::Node as TsNode;

const MAX_MACRO_ITEMS: usize = 128;
const MAX_TREE_DEPTH: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum MacroItemKind {
    Struct,
    Enum,
    Function,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum MacroVisibility {
    Public,
    Private,
    VisParam,
}

impl MacroVisibility {
    pub(super) fn resolve(self, invocation_public: bool) -> bool {
        match self {
            Self::Public => true,
            Self::Private => false,
            Self::VisParam => invocation_public,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct MacroMethodSpec {
    pub(super) name: String,
    pub(super) is_static: bool,
    pub(super) visibility: MacroVisibility,
    pub(super) synth_return: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct MacroConstSpec {
    pub(super) name: String,
    pub(super) visibility: MacroVisibility,
}

/// Parsed `macro_rules!` item template, persisted on its macro node so projection can run across modules.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct MacroTemplate {
    pub(super) name: String,
    pub(super) kind: MacroItemKind,
    pub(super) visibility: MacroVisibility,
    pub(super) has_variant_repetition: bool,
    pub(super) derives: Vec<String>,
    pub(super) methods: Vec<MacroMethodSpec>,
    pub(super) consts: Vec<MacroConstSpec>,
    pub(super) has_from_str: bool,
}

/// Module-level invocation of a macro with no file-local template, resolved by the pre-link pass.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct PendingInvocation {
    pub(super) macro_path: String,
    pub(super) item_name: String,
    pub(super) public: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) variants: Vec<String>,
    pub(super) line: usize,
    pub(super) end_line: usize,
}

pub(super) fn collect_templates(root: TsNode<'_>, source: &str) -> HashMap<String, MacroTemplate> {
    let mut map = HashMap::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if node.kind() == "macro_definition" {
            if let Some(template) = parse_macro_definition(node, source) {
                map.entry(template.name.clone()).or_insert(template);
            }
            continue;
        }
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if matches!(
                child.kind(),
                "declaration_list" | "mod_item" | "macro_definition"
            ) {
                stack.push(child);
            }
        }
    }
    map
}

fn contains_macro_self_call(
    tree: TsNode<'_>,
    macro_name: &str,
    source: &str,
    depth: usize,
) -> bool {
    if depth > MAX_TREE_DEPTH {
        return false;
    }
    let mut cursor = tree.walk();
    let children: Vec<_> = tree.children(&mut cursor).collect();
    for (idx, child) in children.iter().enumerate() {
        if child.kind() == "token_tree" {
            if contains_macro_self_call(*child, macro_name, source, depth + 1) {
                return true;
            }
            continue;
        }
        if text(*child, source).trim() == macro_name
            && children
                .get(idx + 1)
                .is_some_and(|next| text(*next, source).trim().starts_with('!'))
        {
            return true;
        }
    }
    false
}

fn left_starts_with_at_tag(left: TsNode<'_>, source: &str) -> bool {
    let mut cursor = left.walk();
    for child in left.children(&mut cursor) {
        let tok = text(child, source).trim();
        if tok.is_empty() || matches!(tok, "(" | "[" | "{") || child.kind().contains("comment") {
            continue;
        }
        return tok == "@" || tok.starts_with('@');
    }
    false
}

pub(super) fn parse_macro_definition(node: TsNode<'_>, source: &str) -> Option<MacroTemplate> {
    let name = text(node.child_by_field_name("name")?, source).trim();
    if name.is_empty() {
        return None;
    }
    let mut cursor = node.walk();
    let rules: Vec<_> = node
        .named_children(&mut cursor)
        .filter(|child| child.kind() == "macro_rule")
        .collect();
    if rules.iter().any(|rule| {
        rule.child_by_field_name("left")
            .is_some_and(|left| left_starts_with_at_tag(left, source))
            || rule
                .child_by_field_name("right")
                .is_some_and(|right| contains_macro_self_call(right, name, source, 0))
    }) {
        return None;
    }
    for rule in rules {
        let Some(left) = rule.child_by_field_name("left") else {
            continue;
        };
        let Some(right) = rule.child_by_field_name("right") else {
            continue;
        };
        if let Some(template) = parse_macro_rule(name, left, right, source) {
            return Some(template);
        }
    }
    None
}

fn collect_rule_metavars(
    node: TsNode<'_>,
    source: &str,
    depth: usize,
    in_rep: bool,
    top_idents: &mut Vec<String>,
    rep_idents: &mut Vec<String>,
    vis_params: &mut Vec<String>,
) {
    if depth > MAX_TREE_DEPTH {
        return;
    }
    if node.kind() == "token_binding_pattern" {
        if let (Some(name_n), Some(type_n)) = (
            node.child_by_field_name("name"),
            node.child_by_field_name("type"),
        ) {
            let var = text(name_n, source)
                .trim()
                .trim_start_matches('$')
                .to_owned();
            match text(type_n, source).trim() {
                "ident" => {
                    if in_rep {
                        rep_idents.push(var);
                    } else {
                        top_idents.push(var);
                    }
                }
                "vis" if !in_rep => vis_params.push(var),
                _ => {}
            }
        }
        return;
    }
    let next_rep = in_rep || node.kind() == "token_repetition_pattern";
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_rule_metavars(
            child,
            source,
            depth + 1,
            next_rep,
            top_idents,
            rep_idents,
            vis_params,
        );
    }
}

fn token_at_child_is<'a>(children: &[TsNode<'a>], idx: usize, source: &'a str) -> &'a str {
    children
        .get(idx)
        .map_or("", |node| source[node.byte_range()].trim())
}

fn visibility_before(
    children: &[TsNode<'_>],
    kw_idx: usize,
    source: &str,
    vis_params: &[String],
) -> MacroVisibility {
    if kw_idx > 0 {
        let prev = token_at_child_is(children, kw_idx - 1, source);
        if prev == "pub" {
            return MacroVisibility::Public;
        }
        if let Some(var) = prev.strip_prefix('$') {
            if vis_params.iter().any(|p| p == var) {
                return MacroVisibility::VisParam;
            }
        } else if kw_idx > 1
            && token_at_child_is(children, kw_idx - 2, source) == "$"
            && vis_params.iter().any(|p| p == prev)
        {
            return MacroVisibility::VisParam;
        }
    }
    MacroVisibility::Private
}

fn scan_macro_item_header(
    children: &[TsNode<'_>],
    source: &str,
    top_idents: &[String],
    rep_idents: &[String],
    vis_params: &[String],
    derives: &mut Vec<&'static str>,
) -> Option<(MacroItemKind, String, MacroVisibility, bool)> {
    let mut item_kind = None;
    let mut type_param = None;
    let mut visibility = MacroVisibility::Private;
    let mut has_variant_repetition = false;

    for (idx, child) in children.iter().enumerate() {
        let tok = text(*child, source).trim();
        if tok == "#" {
            if let Some(attr_tree) = children.get(idx + 1).filter(|n| n.kind() == "token_tree") {
                let raw_attr = format!("#{}", text(*attr_tree, source));
                parse_derive_attribute_text(&raw_attr, derives);
            }
        }
        if item_kind.is_some() || !matches!(tok, "struct" | "enum" | "fn") {
            continue;
        }
        let raw_next = token_at_child_is(children, idx + 1, source);
        let next_tok = raw_next.trim_start_matches('$');
        if !top_idents.iter().any(|var| var == next_tok) {
            continue;
        }
        item_kind = Some(match tok {
            "struct" => MacroItemKind::Struct,
            "enum" => MacroItemKind::Enum,
            _ => MacroItemKind::Function,
        });
        type_param = Some(raw_next.to_owned());
        visibility = visibility_before(children, idx, source, vis_params);
        if tok == "enum" {
            has_variant_repetition = children
                .get(idx + 2)
                .filter(|n| n.kind() == "token_tree")
                .is_some_and(|body| contains_rep_ident(*body, rep_idents, source, 0));
        }
    }
    Some((item_kind?, type_param?, visibility, has_variant_repetition))
}

fn collect_macro_impl_members(
    children: &[TsNode<'_>],
    source: &str,
    type_param: &str,
    visibility: MacroVisibility,
    vis_params: &[String],
) -> (Vec<MacroMethodSpec>, Vec<MacroConstSpec>, bool) {
    let mut methods = Vec::new();
    let mut consts = Vec::new();
    let mut has_from_str = false;

    for (idx, child) in children.iter().enumerate() {
        if text(*child, source).trim() != "impl" {
            continue;
        }
        let mut cursor_idx = idx + 1;
        while cursor_idx < children.len() {
            let tok = token_at_child_is(children, cursor_idx, source);
            if tok == type_param {
                let is_display = children[(idx + 1)..cursor_idx].iter().any(|scan| {
                    let st = text(*scan, source).trim();
                    st == "Display" || st.ends_with("::Display") || st == "ToString"
                });
                let has_for = children[(idx + 1)..cursor_idx]
                    .iter()
                    .any(|scan| text(*scan, source).trim() == "for");
                if has_for
                    && is_display
                    && !methods
                        .iter()
                        .any(|existing: &MacroMethodSpec| existing.name == "to_string")
                {
                    methods.push(MacroMethodSpec {
                        name: "to_string".to_owned(),
                        is_static: false,
                        visibility,
                        synth_return: Some("String".to_owned()),
                    });
                }
                if let Some(body) = children.get(cursor_idx + 1).filter(|n| {
                    n.kind() == "token_tree" && text(**n, source).trim().starts_with('{')
                }) {
                    extract_impl_members(*body, source, vis_params, &mut methods, &mut consts);
                }
                break;
            }
            if tok == "FromStr" {
                has_from_str |= ((cursor_idx + 1)..children.len().min(cursor_idx + 6))
                    .map(|scan| token_at_child_is(children, scan, source))
                    .take_while(|st| !st.starts_with('{'))
                    .any(|st| st == type_param);
            }
            if children[cursor_idx].kind() == "token_tree"
                && text(children[cursor_idx], source).trim().starts_with('{')
            {
                break;
            }
            cursor_idx += 1;
        }
    }
    (methods, consts, has_from_str)
}

fn parse_macro_rule(
    macro_name: &str,
    left: TsNode<'_>,
    right: TsNode<'_>,
    source: &str,
) -> Option<MacroTemplate> {
    let mut top_idents = Vec::new();
    let mut rep_idents = Vec::new();
    let mut vis_params = Vec::new();
    collect_rule_metavars(
        left,
        source,
        0,
        false,
        &mut top_idents,
        &mut rep_idents,
        &mut vis_params,
    );
    if top_idents.is_empty() {
        return None;
    }

    let mut cursor = right.walk();
    let children: Vec<_> = right.children(&mut cursor).collect();
    let mut derives = Vec::new();
    let (item_kind, type_param, visibility, has_variant_repetition) = scan_macro_item_header(
        &children,
        source,
        &top_idents,
        &rep_idents,
        &vis_params,
        &mut derives,
    )?;
    let (methods, consts, has_from_str) = if item_kind == MacroItemKind::Function {
        (Vec::new(), Vec::new(), false)
    } else {
        collect_macro_impl_members(&children, source, &type_param, visibility, &vis_params)
    };

    Some(MacroTemplate {
        name: macro_name.to_owned(),
        kind: item_kind,
        visibility,
        has_variant_repetition,
        derives: derives.into_iter().map(str::to_owned).collect(),
        methods,
        consts,
        has_from_str,
    })
}

fn contains_rep_ident(node: TsNode<'_>, rep_idents: &[String], source: &str, depth: usize) -> bool {
    if depth > MAX_TREE_DEPTH || rep_idents.is_empty() {
        return false;
    }
    if node.kind() == "token_repetition" {
        let rep_text = text(node, source);
        return rep_idents
            .iter()
            .any(|var| rep_text.contains(&format!("${var}")) || rep_text.contains(var));
    }
    let mut cursor = node.walk();
    let found = node
        .children(&mut cursor)
        .any(|child| contains_rep_ident(child, rep_idents, source, depth + 1));
    found
}

fn extract_impl_members(
    body: TsNode<'_>,
    source: &str,
    vis_params: &[String],
    methods: &mut Vec<MacroMethodSpec>,
    consts: &mut Vec<MacroConstSpec>,
) {
    let mut cursor = body.walk();
    let children: Vec<_> = body.children(&mut cursor).collect();
    let mut idx = 0;
    while idx < children.len() {
        let tok = token_at_child_is(&children, idx, source);
        if tok == "const" {
            let next_tok = token_at_child_is(&children, idx + 1, source);
            if next_tok != "fn" && is_plain_ident(next_tok) {
                consts.push(MacroConstSpec {
                    name: next_tok.to_owned(),
                    visibility: visibility_before(&children, idx, source, vis_params),
                });
            }
        } else if tok == "fn" {
            let fn_name = token_at_child_is(&children, idx + 1, source);
            if is_plain_ident(fn_name) {
                let qualifier_idx = if idx > 0
                    && matches!(
                        token_at_child_is(&children, idx - 1, source),
                        "const" | "async"
                    ) {
                    idx - 1
                } else {
                    idx
                };
                let visibility = visibility_before(&children, qualifier_idx, source, vis_params);
                let mut scan = idx + 2;
                let mut params_node = None;
                while scan < children.len() && scan < idx + 6 {
                    if children[scan].kind() == "token_tree"
                        && text(children[scan], source).trim().starts_with('(')
                    {
                        params_node = Some(children[scan]);
                        break;
                    }
                    if text(children[scan], source).trim().starts_with('{') {
                        break;
                    }
                    scan += 1;
                }
                let is_static = params_node.is_none_or(|params| {
                    let p = text(params, source);
                    let inner = p
                        .trim()
                        .strip_prefix('(')
                        .and_then(|s| s.strip_suffix(')'))
                        .unwrap_or("")
                        .trim_start();
                    !(inner.starts_with("&self")
                        || inner.starts_with("&mut self")
                        || inner.starts_with("self")
                        || inner.starts_with("mut self"))
                });
                let synth_return = if let Some(params_pos) = params_node.map(|_| scan) {
                    parse_synth_return(&children[params_pos + 1..], source).map(str::to_owned)
                } else {
                    None
                };
                if !methods.iter().any(|existing| existing.name == fn_name) {
                    methods.push(MacroMethodSpec {
                        name: fn_name.to_owned(),
                        is_static,
                        visibility,
                        synth_return,
                    });
                }
            }
        }
        idx += 1;
    }
}

fn parse_synth_return(rest: &[TsNode<'_>], source: &str) -> Option<&'static str> {
    let mut arrow_pos = None;
    for (idx, node) in rest.iter().take(6).enumerate() {
        let tok = text(*node, source).trim();
        if tok == "->" {
            arrow_pos = Some(idx);
            break;
        }
        if tok.starts_with('{') || tok == ";" {
            return None;
        }
    }
    let arrow = arrow_pos?;
    let mut ret_tokens = String::new();
    for node in rest.iter().skip(arrow + 1).take(12) {
        let tok = text(*node, source).trim();
        if tok.starts_with('{') || tok == "where" || tok == ";" {
            break;
        }
        if !ret_tokens.is_empty() {
            ret_tokens.push(' ');
        }
        ret_tokens.push_str(tok);
    }
    let compact: String = ret_tokens.chars().filter(|c| !c.is_whitespace()).collect();
    if compact == "Self" {
        Some("Self")
    } else if compact.starts_with("Result<Self") {
        Some("Result<Self>")
    } else if compact.starts_with("Option<Self") {
        Some("Option<Self>")
    } else if compact == "&str" || compact == "&'staticstr" {
        Some("str")
    } else if compact == "String" {
        Some("String")
    } else if compact == "bool" {
        Some("bool")
    } else if compact == "usize" {
        Some("usize")
    } else {
        None
    }
}

fn is_plain_ident(tok: &str) -> bool {
    !tok.is_empty()
        && !matches!(
            tok,
            "pub"
                | "crate"
                | "super"
                | "self"
                | "Self"
                | "struct"
                | "enum"
                | "impl"
                | "fn"
                | "const"
        )
        && tok.starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '_')
        && tok
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn next_macro_token<'a>(
    children: &[TsNode<'a>],
    idx: &mut usize,
    source: &'a str,
) -> Option<&'a str> {
    while *idx < children.len() {
        let child = children[*idx];
        let kind = child.kind();
        if kind.contains("comment") || matches!(kind, "(" | ")" | "{" | "}" | "[" | "]") {
            *idx += 1;
            continue;
        }
        let tok = text(child, source).trim();
        if skip_attr_token(children, tok, idx) {
            continue;
        }
        return Some(tok);
    }
    None
}

pub(super) fn extract_invocation_name_and_variants(
    args_tree: TsNode<'_>,
    source: &str,
    extract_variants: bool,
) -> Option<(String, bool, Vec<String>)> {
    let mut cursor = args_tree.walk();
    let children: Vec<_> = args_tree.children(&mut cursor).collect();
    let mut item_name = None;
    let mut invocation_public = false;
    let mut idx = 0;
    while let Some(tok) = next_macro_token(&children, &mut idx, source) {
        if tok == "pub" {
            let scoped = children.get(idx + 1).is_some_and(|next| {
                next.kind() == "token_tree" && text(*next, source).trim().starts_with('(')
            });
            invocation_public = !scoped;
            idx += 1;
            continue;
        }
        if is_plain_ident(tok) {
            item_name = Some(tok.to_owned());
            idx += 1;
            break;
        }
        idx += 1;
    }
    let item_name = item_name?;
    let mut variants = Vec::new();
    if extract_variants {
        for child in &children[idx..] {
            if child.kind() == "token_tree" && text(*child, source).trim().starts_with('{') {
                collect_enum_variants(*child, source, &mut variants);
                break;
            }
        }
    }
    Some((item_name, invocation_public, variants))
}

fn skip_attr_token(children: &[TsNode<'_>], tok: &str, idx: &mut usize) -> bool {
    if tok != "#" {
        return false;
    }
    *idx += 1;
    if *idx < children.len() && children[*idx].kind() == "token_tree" {
        *idx += 1;
    }
    true
}

fn collect_enum_variants(body: TsNode<'_>, source: &str, out: &mut Vec<String>) {
    let mut cursor = body.walk();
    let children: Vec<_> = body.children(&mut cursor).collect();
    let mut expect_variant = true;
    let mut idx = 0;
    while idx < children.len() && out.len() < MAX_MACRO_ITEMS {
        let child = children[idx];
        let kind = child.kind();
        if kind.contains("comment") {
            idx += 1;
            continue;
        }
        let tok = text(child, source).trim();
        if matches!(tok, "{" | "}" | "") {
            idx += 1;
            continue;
        }
        if skip_attr_token(&children, tok, &mut idx) {
            continue;
        }
        if tok == "," {
            expect_variant = true;
            idx += 1;
            continue;
        }
        if expect_variant && is_plain_ident(tok) {
            if !out.iter().any(|existing| existing == tok) {
                out.push(tok.to_owned());
            }
            expect_variant = false;
        }
        idx += 1;
    }
}

fn push_transcription_impl_traits(tree: TsNode<'_>, source: &str, out: &mut Vec<String>) {
    let mut cursor = tree.walk();
    let children: Vec<_> = tree.children(&mut cursor).collect();
    let mut tokens = Vec::new();
    for child in &children {
        if child.kind() == "token_tree" {
            push_transcription_impl_traits(*child, source, out);
        } else if !child.kind().contains("comment")
            && !matches!(
                child.kind(),
                "string_literal" | "raw_string_literal" | "char_literal"
            )
        {
            let tok = text(*child, source).trim();
            if !tok.is_empty() {
                tokens.push(tok);
            }
        }
    }
    let mut idx = 0;
    while idx < tokens.len() {
        let prev_path_sep = idx > 0 && matches!(tokens[idx - 1], "." | "::");
        if tokens[idx] != "impl" || prev_path_sep {
            idx += 1;
            continue;
        }
        let mut cursor_idx = idx + 1;
        if tokens.get(cursor_idx).copied() == Some("<") {
            let mut angle = 1usize;
            cursor_idx += 1;
            while cursor_idx < tokens.len() && angle > 0 {
                match tokens[cursor_idx] {
                    "<" => angle += 1,
                    ">" => angle -= 1,
                    _ => {}
                }
                cursor_idx += 1;
            }
        }
        let mut trait_path = String::new();
        let mut generic_depth = 0usize;
        let mut aborted = false;
        while cursor_idx < tokens.len() {
            let tok = tokens[cursor_idx];
            if generic_depth == 0 && tok == "for" {
                break;
            }
            if generic_depth == 0 && matches!(tok, ";" | "{" | "=" | "fn" | "type" | "const") {
                aborted = true;
                break;
            }
            match tok {
                "<" => generic_depth += 1,
                ">" => generic_depth = generic_depth.saturating_sub(1),
                _ if generic_depth == 0 => trait_path.push_str(tok),
                _ => {}
            }
            cursor_idx += 1;
        }
        let has_metavar_target = tokens.get(cursor_idx + 1).copied().is_some_and(|tok| {
            tok.strip_prefix('$').is_some_and(is_plain_ident)
                || (tok == "$"
                    && tokens
                        .get(cursor_idx + 2)
                        .copied()
                        .is_some_and(is_plain_ident))
        });
        if !aborted && tokens.get(cursor_idx).copied() == Some("for") && has_metavar_target {
            let clean = trait_path.trim();
            if !clean.is_empty()
                && !clean
                    .trim_start_matches("$crate::")
                    .contains(['$', '(', '{'])
                && !out.iter().any(|existing| existing == clean)
            {
                out.push(clean.to_owned());
            }
        }
        idx = cursor_idx.max(idx + 1);
    }
}

pub(in crate::languages::rust) fn extract_macro_impl_traits(
    tree: TsNode<'_>,
    source: &str,
    out: &mut Vec<String>,
) {
    push_transcription_impl_traits(tree, source, out);
}

pub(super) fn extract_invocation_target_path(
    args_tree: TsNode<'_>,
    source: &str,
) -> Option<String> {
    let mut cursor = args_tree.walk();
    let mut path = String::new();
    let mut idx = 0usize;
    let children: Vec<_> = args_tree.children(&mut cursor).collect();
    while let Some(tok) = next_macro_token(&children, &mut idx, source) {
        if tok == "," || tok == ";" {
            break;
        }
        if matches!(tok, "::" | "crate" | "self" | "super")
            || (tok.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && tok.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        {
            path.push_str(tok);
            idx += 1;
            continue;
        }
        break;
    }
    let last_seg = path.rsplit("::").next()?;
    last_seg
        .starts_with(|ch: char| ch.is_ascii_uppercase())
        .then_some(path)
}
