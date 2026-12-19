//! Profile-declared signature facts: parameters, return types, visibility, annotations, and test roles.

use crate::ast::syntax::text;
use acdd_core::contracts::facts::TestRole;
use std::collections::{BTreeMap, HashMap};
use tree_sitter::Node;

/// Where a signature part sits relative to a declaration or parameter node.
#[derive(Clone, Copy, Debug)]
pub enum Pick {
    /// Every child under this field name.
    Field(&'static str),
    /// Every named child of one of these kinds.
    Kind(&'static [&'static str]),
    /// The first named child that follows an anonymous child of this kind.
    After(&'static str),
    /// The node itself.
    Itself,
}

impl Pick {
    fn all<'t>(self, node: Node<'t>) -> Vec<Node<'t>> {
        let mut cursor = node.walk();
        match self {
            Self::Field(name) => node.children_by_field_name(name, &mut cursor).collect(),
            Self::Kind(kinds) => node
                .named_children(&mut cursor)
                .filter(|child| kinds.contains(&child.kind()))
                .collect(),
            Self::After(token) => {
                let mut seen = false;
                node.children(&mut cursor)
                    .filter(|child| {
                        let hit = seen && child.is_named();
                        seen = !hit && (seen || child.kind() == token);
                        hit
                    })
                    .collect()
            }
            Self::Itself => vec![node],
        }
    }
}

/// First non-empty match among `picks`, in declaration order.
fn resolve<'t>(picks: &[Pick], node: Node<'t>) -> Vec<Node<'t>> {
    picks
        .iter()
        .map(|pick| pick.all(node))
        .find(|found| !found.is_empty())
        .unwrap_or_default()
}

/// Grammar vocabulary for one language's callable signatures and declaration modifiers.
#[derive(Clone, Copy, Debug)]
pub struct SignatureSpec {
    /// Parameter-list node of a callable.
    pub parameter_list: &'static [Pick],
    /// Parameter node kinds directly under the list (receivers live elsewhere and never match).
    pub parameter_kinds: &'static [&'static str],
    /// Identifiers a parameter binds.
    pub param_name: &'static [Pick],
    /// Declared type of a parameter.
    pub param_type: &'static [Pick],
    /// Declared return type of a callable.
    pub return_type: &'static [Pick],
    /// Kinds whose words are declaration modifiers.
    pub modifiers: &'static [&'static str],
    /// Modifier words paired with whether they declare public visibility.
    pub visibility_words: &'static [(&'static str, bool)],
    /// Whether a declaration that states no visibility is public.
    pub default_public: bool,
    /// Parent kinds whose members are public unless they state otherwise.
    pub public_parents: &'static [&'static str],
    /// Standalone sibling statements that switch the visibility of the declarations after them.
    pub sections: &'static [(&'static str, bool)],
    /// Annotation names that mark a test case.
    pub test_markers: &'static [&'static str],
    /// Callable name prefixes that mark a test case inside test files.
    pub test_prefixes: &'static [&'static str],
    /// Enclosing class name suffixes that admit `test_prefixes` instead of the test-file role.
    pub test_classes: &'static [&'static str],
}

impl SignatureSpec {
    /// Empty spec suitable for struct update syntax in `static` items.
    pub const DEFAULT: Self = Self {
        parameter_list: &[],
        parameter_kinds: &[],
        param_name: &[],
        param_type: &[],
        return_type: &[],
        modifiers: &[],
        visibility_words: &[],
        default_public: true,
        public_parents: &[],
        sections: &[],
        test_markers: &[],
        test_prefixes: &[],
        test_classes: &[],
    };

    /// Reads the declared signature facts of `node`.
    pub(crate) fn extract(
        &self,
        node: Node<'_>,
        source: &str,
        is_decorator: &dyn Fn(Node<'_>) -> bool,
        is_callable: bool,
        marks: &mut SectionMarks,
    ) -> SignatureFacts {
        let (params, param_types, returned) = if is_callable {
            self.signature(node, source)
        } else {
            Default::default()
        };
        let declares_visibility = !self.visibility_words.is_empty() || !self.sections.is_empty();
        SignatureFacts {
            params,
            param_types,
            returned,
            is_public: declares_visibility
                .then(|| self.is_public(node, source, is_decorator, marks)),
        }
    }

    /// Whether one of the decorator nodes names a test marker by its terminal identifier (the `name` field chain,
    /// else the last non-argument, non-comment child), independent of qualifiers, comments, and whitespace.
    pub(crate) fn marks_test<'t>(
        &self,
        decorators: impl IntoIterator<Item = Node<'t>>,
        source: &str,
    ) -> bool {
        decorators.into_iter().any(|decorator| {
            let mut node = decorator;
            while let Some(next) = node.child_by_field_name("name").or_else(|| {
                let mut cursor = node.walk();
                let last = node
                    .named_children(&mut cursor)
                    .filter(|c| !c.kind().contains("comment") && !c.kind().contains("argument"))
                    .last();
                last
            }) {
                node = next;
            }
            self.test_markers.contains(&text(node, source).trim())
        })
    }

    /// Test role of a callable named `name`: a `marked` test annotation, or a name prefix inside a test file
    /// (or, for languages declaring `test_classes`, inside an enclosing class with one of those name suffixes).
    pub(crate) fn test_role(
        &self,
        (name, enclosing, in_test_file): (&str, Option<&str>, bool),
        marked: bool,
    ) -> Option<TestRole> {
        let in_scope = if self.test_classes.is_empty() {
            in_test_file
        } else {
            enclosing.is_some_and(|class| self.test_classes.iter().any(|s| class.ends_with(s)))
        };
        let named = in_scope && self.test_prefixes.iter().any(|p| name.starts_with(p));
        (marked || named).then_some(TestRole::TestCase)
    }

    fn signature(
        &self,
        node: Node<'_>,
        source: &str,
    ) -> (Vec<String>, BTreeMap<String, String>, Option<String>) {
        let (mut params, mut param_types) = (Vec::new(), BTreeMap::new());
        for list in resolve(self.parameter_list, node) {
            let mut cursor = list.walk();
            for param in list
                .named_children(&mut cursor)
                .filter(|child| self.parameter_kinds.contains(&child.kind()))
            {
                let ty = resolve(self.param_type, param)
                    .first()
                    .map(|ty| text(*ty, source).trim().to_owned());
                for name in resolve(self.param_name, param) {
                    let name = text(name, source).trim().to_owned();
                    if let Some(ty) = &ty {
                        param_types.insert(name.clone(), ty.clone());
                    }
                    params.push(name);
                }
            }
        }
        let returned = resolve(self.return_type, node)
            .first()
            .map(|ret| text(*ret, source).trim().to_owned());
        (params, param_types, returned)
    }

    fn is_public(
        &self,
        node: Node<'_>,
        source: &str,
        is_decorator: &dyn Fn(Node<'_>) -> bool,
        marks: &mut SectionMarks,
    ) -> bool {
        let mut words = Vec::new();
        let mut cursor = node.walk();
        for child in node
            .children(&mut cursor)
            .filter(|child| self.modifiers.contains(&child.kind()))
        {
            self.modifier_words(child, source, is_decorator, &mut words);
        }
        let declared = words.iter().find_map(|word| {
            self.visibility_words
                .iter()
                .find_map(|(known, visibility)| (known == word).then_some(*visibility))
        });
        declared
            .or_else(|| self.section_at(node, source, marks))
            .unwrap_or_else(|| {
                node.parent()
                    .is_some_and(|parent| self.public_parents.contains(&parent.kind()))
                    || self.default_public
            })
    }

    /// Visibility set by the last section statement before `node`; each parent's statements are scanned once.
    fn section_at(&self, node: Node<'_>, source: &str, marks: &mut SectionMarks) -> Option<bool> {
        let parent = node.parent().filter(|_| !self.sections.is_empty())?;
        let found = marks.entry(parent.id()).or_insert_with(|| {
            let mut cursor = parent.walk();
            let statements: Vec<_> = parent.named_children(&mut cursor).collect();
            statements
                .into_iter()
                .filter_map(|statement| {
                    let word = text(statement, source).trim();
                    let (_, visibility) = self.sections.iter().find(|(known, _)| *known == word)?;
                    Some((statement.start_byte(), *visibility))
                })
                .collect()
        });
        let before = found.partition_point(|(start, _)| *start < node.start_byte());
        before.checked_sub(1).map(|last| found[last].1)
    }

    fn modifier_words<'s>(
        &self,
        node: Node<'_>,
        source: &'s str,
        is_decorator: &dyn Fn(Node<'_>) -> bool,
        words: &mut Vec<&'s str>,
    ) {
        if node.child_count() == 0 {
            words.push(text(node, source).trim());
            return;
        }
        let mut cursor = node.walk();
        for child in node
            .children(&mut cursor)
            .filter(|child| !is_decorator(*child))
        {
            self.modifier_words(child, source, is_decorator, words);
        }
    }
}

/// Section statements per parent syntax node id: `(start byte, visibility it switches to)`.
pub(crate) type SectionMarks = HashMap<usize, Vec<(usize, bool)>>;

/// Signature facts read from one declaration.
#[derive(Default)]
pub(crate) struct SignatureFacts {
    pub(crate) params: Vec<String>,
    pub(crate) param_types: BTreeMap<String, String>,
    pub(crate) returned: Option<String>,
    pub(crate) is_public: Option<bool>,
}
