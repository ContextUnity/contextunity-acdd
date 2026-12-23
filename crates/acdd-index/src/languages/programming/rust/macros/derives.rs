use crate::ast::syntax::text;
use crate::models::details::{AttributeRoles, NodeDetailKey};
use crate::models::node_id::NodeId;
use crate::models::{Edge, Facts, Node};
use serde_json::json;
use std::collections::HashSet;
use tree_sitter::Node as TsNode;

fn canonical_derive_trait(raw: &str) -> Option<&'static str> {
    let short = raw.trim().rsplit("::").next()?.trim();
    match short {
        "Default" => Some("Default"),
        "Clone" => Some("Clone"),
        "Copy" => Some("Copy"),
        "Debug" => Some("Debug"),
        "PartialEq" => Some("PartialEq"),
        "Eq" => Some("Eq"),
        "PartialOrd" => Some("PartialOrd"),
        "Ord" => Some("Ord"),
        "Hash" => Some("Hash"),
        "Serialize" => Some("Serialize"),
        "Deserialize" => Some("Deserialize"),
        "Parser" => Some("Parser"),
        _ => None,
    }
}

fn has_clap_parser_signal(node: TsNode<'_>, source: &str) -> bool {
    let mut has_explicit_clap = false;
    let mut has_clap_attr = false;
    for_each_preceding_attribute(node, |sibling| {
        let raw = text(sibling, source);
        let compact: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
        if compact.contains("clap::Parser")
            || compact.starts_with("#[command(")
            || compact.starts_with("#[clap(")
        {
            has_clap_attr = true;
            if compact.contains("clap::Parser") {
                has_explicit_clap = true;
            }
        }
    });
    if has_explicit_clap || has_clap_attr {
        return true;
    }
    let body_text = text(node, source);
    if body_text.contains("#[command(")
        || body_text.contains("#[arg(")
        || body_text.contains("#[clap(")
    {
        return true;
    }
    let mut root = node;
    while let Some(parent) = root.parent() {
        root = parent;
    }
    let mut cursor = root.walk();
    let found = root.named_children(&mut cursor).any(|child| {
        child.kind() == "use_declaration" && {
            let txt = text(child, source);
            txt.contains("clap::") && txt.contains("Parser")
        }
    });
    found
}

fn parse_derive_inner(inner: &str, out: &mut Vec<&'static str>) {
    for part in inner.split(',') {
        if let Some(canonical) = canonical_derive_trait(part) {
            if !out.contains(&canonical) {
                out.push(canonical);
            }
        }
    }
}

pub(super) fn parse_derive_attribute_text(attr: &str, out: &mut Vec<&'static str>) {
    let trimmed = attr.trim();
    let Some(body) = trimmed.strip_prefix("#[").and_then(|s| s.strip_suffix(']')) else {
        return;
    };
    let body = body.trim();
    if let Some(rest) = body
        .strip_prefix("derive")
        .map(str::trim_start)
        .and_then(|s| s.strip_prefix('('))
        .and_then(|s| s.strip_suffix(')'))
    {
        parse_derive_inner(rest, out);
    }
}

pub(in crate::languages::programming::rust) struct SyntheticOwner<'a> {
    pub id: &'a str,
    pub qualname: &'a str,
    pub name: &'a str,
    pub path: &'a str,
    pub line: usize,
    pub end_line: usize,
    pub is_public: bool,
    pub is_test: bool,
}

pub(in crate::languages::programming::rust) fn for_each_preceding_attribute(
    node: TsNode<'_>,
    mut f: impl FnMut(TsNode<'_>),
) {
    let mut previous = node.prev_named_sibling();
    while let Some(sibling) = previous {
        if sibling.kind() == "attribute_item" {
            f(sibling);
        } else if !sibling.kind().contains("comment") {
            break;
        }
        previous = sibling.prev_named_sibling();
    }
}

pub(in crate::languages::programming::rust) fn extract_derives(
    node: TsNode<'_>,
    source: &str,
) -> Vec<&'static str> {
    let mut derives = Vec::new();
    for_each_preceding_attribute(node, |sibling| {
        parse_derive_attribute_text(text(sibling, source), &mut derives);
    });
    if derives.contains(&"Parser") && !has_clap_parser_signal(node, source) {
        derives.retain(|trait_name| *trait_name != "Parser");
    }
    derives
}

fn derive_methods(trait_name: &str) -> &'static [(&'static str, bool, Option<&'static str>)] {
    match trait_name {
        "Default" => &[("default", true, Some("Self"))],
        "Clone" => &[("clone", false, Some("Self")), ("clone_from", false, None)],
        "Debug" => &[("fmt", false, None)],
        "PartialEq" => &[("eq", false, None), ("ne", false, None)],
        "PartialOrd" => &[
            ("partial_cmp", false, None),
            ("lt", false, None),
            ("le", false, None),
            ("gt", false, None),
            ("ge", false, None),
        ],
        "Ord" => &[
            ("cmp", false, None),
            ("max", false, Some("Self")),
            ("min", false, Some("Self")),
            ("clamp", false, Some("Self")),
        ],
        "Hash" => &[("hash", false, None)],
        "Serialize" => &[("serialize", false, None)],
        "Deserialize" => &[("deserialize", true, Some("Result<Self>"))],
        "Parser" => &[
            ("parse", true, Some("Self")),
            ("try_parse", true, Some("Result<Self>")),
            ("parse_from", true, Some("Self")),
            ("try_parse_from", true, Some("Result<Self>")),
            ("command", true, None),
            ("update_from_arg_matches", false, Some("Result<Self>")),
        ],
        _ => &[],
    }
}

pub(in crate::languages::programming::rust) fn synthesize_derive_methods(
    owner: &SyntheticOwner<'_>,
    derives: &[impl AsRef<str>],
    facts: &mut Facts,
) {
    if derives.is_empty() {
        return;
    }
    let mut existing: HashSet<String> = facts
        .nodes
        .iter()
        .filter(|node| {
            node.kind == crate::models::tags::NodeKind::Method
                && node
                    .qualname
                    .rsplit_once('.')
                    .is_some_and(|(scope, _)| scope == owner.qualname)
        })
        .map(|node| node.name.clone())
        .collect();
    for trait_name in derives.iter().map(AsRef::as_ref) {
        for &(method_name, is_static, synth_return) in derive_methods(trait_name) {
            if !existing.insert(method_name.to_owned()) {
                continue;
            }
            push_synthetic_method(
                facts,
                owner,
                method_name,
                is_static,
                owner.is_public,
                synth_return,
                Some(trait_name),
            );
        }
    }
}

pub(super) fn push_synthetic_method(
    facts: &mut Facts,
    owner: &SyntheticOwner<'_>,
    method_name: &str,
    is_static: bool,
    is_public: bool,
    synth_return: Option<&str>,
    derive_trait: Option<&str>,
) {
    let id = member_id(owner, method_name);
    if facts.nodes.iter().any(|node| node.id == id) {
        return;
    }
    let mut details = serde_json::Map::new();
    details.insert("is_public".into(), json!(is_public));
    details.insert("is_method".into(), json!(true));
    details.insert("is_static".into(), json!(is_static));
    details.insert(
        "receiver_type".into(),
        json!(crate::languages::programming::rust::RUST_TYPE_SYNTAX.annotation(owner.name)),
    );
    details.insert("synthesized".into(), json!(true));
    if let Some(ret) = synth_return {
        details.insert("rust_synth_return".into(), json!(ret));
    }
    if derive_trait.is_some_and(super::attributes::is_wire_derive) {
        details.insert(
            NodeDetailKey::ATTRIBUTE_ROLES.into(),
            json!(AttributeRoles {
                wire_schema: true,
                ..AttributeRoles::default()
            }),
        );
    }
    facts.push_node(Node {
        native_semantic: None,
        id: id.clone(),
        kind: crate::models::tags::NodeKind::Method,
        name: method_name.into(),
        qualname: format!("{}.{method_name}", owner.qualname),
        path: owner.path.into(),
        line: owner.line,
        end_line: owner.line,
        is_test: owner.is_test,
        language: crate::models::tags::LanguageId::Rust,
        generated: true,
        details: serde_json::Value::Object(details),
    });
    facts.push_edge(Edge {
        src: owner.id.into(),
        dst: id,
        kind: "contains".into(),
        path: owner.path.into(),
        line: owner.line,
        evidence: derive_trait.map_or_else(|| "macro_rules".to_owned(), |_| "derive".to_owned()),
        confidence: "exact".into(),
        in_loop: false,
    });
}

pub(super) fn push_synthetic_constant(
    facts: &mut Facts,
    owner: &SyntheticOwner<'_>,
    name: impl AsRef<str>,
    is_public: bool,
    is_enum_variant: bool,
) {
    let name = name.as_ref();
    let const_id = member_id(owner, name);
    let mut details = json!({
        "is_public": is_public,
        "is_static": true,
    });
    if is_enum_variant {
        details["rust_enum_variant"] = json!(true);
    }
    facts.push_node(Node {
        native_semantic: None,
        id: const_id.clone(),
        kind: crate::models::tags::NodeKind::Constant,
        name: name.to_owned(),
        qualname: format!("{}.{name}", owner.qualname),
        path: owner.path.to_owned(),
        line: owner.line,
        end_line: owner.end_line,
        is_test: owner.is_test,
        language: crate::models::tags::LanguageId::Rust,
        generated: true,
        details,
    });
    facts.push_edge(Edge {
        src: owner.id.to_owned(),
        dst: const_id,
        kind: "contains".into(),
        path: owner.path.to_owned(),
        line: owner.line,
        evidence: "macro_rules".into(),
        confidence: "exact".into(),
        in_loop: false,
    });
}

fn member_id(owner: &SyntheticOwner<'_>, member: &str) -> String {
    NodeId::new(
        "rs",
        owner.path,
        owner.line,
        &format!("{}::{member}", owner.name),
    )
    .to_string()
}
