use super::syntax::Syntax;

#[cfg(any(
    feature = "lang-python",
    feature = "lang-rust",
    feature = "lang-typescript"
))]
pub(crate) trait SyntaxCollector<'tree> {
    type Output;
    fn enter(&mut self, node: Syntax<'tree>);
    fn exit(&mut self, node: Syntax<'tree>);
    fn finish(self) -> Self::Output;
}

#[cfg(any(
    feature = "lang-python",
    feature = "lang-rust",
    feature = "lang-typescript"
))]
pub(crate) fn collect<'tree, C: SyntaxCollector<'tree>>(
    root: Syntax<'tree>,
    mut collector: C,
) -> C::Output {
    walk_in_order(root, false, &mut |node, entering| {
        if entering {
            collector.enter(node);
        } else {
            collector.exit(node);
        }
    });
    collector.finish()
}
pub(crate) fn walk_in_order<'tree>(
    root: Syntax<'tree>,
    reversed: bool,
    visitor: &mut impl FnMut(Syntax<'tree>, bool),
) {
    walk_in_order_impl(root, reversed, false, &mut |node, _ancestors, entering| {
        visitor(node, entering);
    });
}

pub(crate) fn walk_in_order_with_ancestors<'tree>(
    root: Syntax<'tree>,
    reversed: bool,
    visitor: &mut impl FnMut(Syntax<'tree>, &[Syntax<'tree>], bool),
) {
    walk_in_order_impl(root, reversed, true, visitor);
}

fn walk_in_order_impl<'tree>(
    root: Syntax<'tree>,
    reversed: bool,
    track_ancestors: bool,
    visitor: &mut impl FnMut(Syntax<'tree>, &[Syntax<'tree>], bool),
) {
    fn first_named_child(cursor: &mut tree_sitter::TreeCursor<'_>, reversed: bool) -> bool {
        if !cursor.goto_first_child() {
            return false;
        }
        if reversed {
            while cursor.goto_next_sibling() {}
            loop {
                if cursor.node().is_named() {
                    return true;
                }
                if !cursor.goto_previous_sibling() {
                    cursor.goto_parent();
                    return false;
                }
            }
        }
        loop {
            if cursor.node().is_named() {
                return true;
            }
            if !cursor.goto_next_sibling() {
                cursor.goto_parent();
                return false;
            }
        }
    }

    fn next_named_sibling(cursor: &mut tree_sitter::TreeCursor<'_>, reversed: bool) -> bool {
        let mut moved = if reversed {
            cursor.goto_previous_sibling()
        } else {
            cursor.goto_next_sibling()
        };
        while moved && !cursor.node().is_named() {
            moved = if reversed {
                cursor.goto_previous_sibling()
            } else {
                cursor.goto_next_sibling()
            };
        }
        moved
    }

    fn ascend_to_next_sibling<'tree>(
        cursor: &mut tree_sitter::TreeCursor<'tree>,
        root_id: usize,
        reversed: bool,
        track_ancestors: bool,
        ancestors: &mut Vec<Syntax<'tree>>,
        visitor: &mut impl FnMut(Syntax<'tree>, &[Syntax<'tree>], bool),
    ) -> bool {
        loop {
            if next_named_sibling(cursor, reversed) {
                return true;
            }
            if !cursor.goto_parent() {
                return false;
            }
            if track_ancestors {
                ancestors.pop();
            }
            let parent = cursor.node();
            visitor(parent, ancestors, false);
            if parent.id() == root_id {
                return false;
            }
        }
    }

    let mut ancestors: Vec<Syntax<'tree>> = Vec::new();
    if track_ancestors {
        if let Some(parent) = root.parent() {
            ancestors.push(parent);
        }
    }
    let mut cursor = root.walk();
    visitor(root, &ancestors, true);
    if track_ancestors {
        ancestors.push(root);
    }
    if !first_named_child(&mut cursor, reversed) {
        if track_ancestors {
            ancestors.pop();
        }
        visitor(root, &ancestors, false);
        return;
    }

    loop {
        let node = cursor.node();
        visitor(node, &ancestors, true);
        if first_named_child(&mut cursor, reversed) {
            if track_ancestors {
                ancestors.push(node);
            }
            continue;
        }
        visitor(node, &ancestors, false);
        if !ascend_to_next_sibling(
            &mut cursor,
            root.id(),
            reversed,
            track_ancestors,
            &mut ancestors,
            visitor,
        ) {
            return;
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BitStack {
    words: [u64; 4],
    depth: u16,
}

impl BitStack {
    #[inline(always)]
    pub(crate) fn new() -> Self {
        Self {
            words: [0; 4],
            depth: 0,
        }
    }

    #[inline(always)]
    pub(crate) fn push(&mut self, bit: bool) {
        let d = self.depth as usize;
        if d < 256 {
            let idx = d / 64;
            let offset = d % 64;
            if bit {
                self.words[idx] |= 1 << offset;
            } else {
                self.words[idx] &= !(1 << offset);
            }
        }
        self.depth += 1;
    }

    #[inline(always)]
    pub(crate) fn pop(&mut self) {
        if self.depth > 0 {
            self.depth -= 1;
        }
    }

    #[inline(always)]
    pub(crate) fn last(&self) -> Option<bool> {
        if self.depth == 0 {
            None
        } else {
            let d = (self.depth - 1) as usize;
            if d < 256 {
                let idx = d / 64;
                let offset = d % 64;
                Some((self.words[idx] & (1 << offset)) != 0)
            } else {
                Some(false)
            }
        }
    }
}

#[inline]
pub(crate) fn advance_cursor(cursor: &mut tree_sitter::TreeCursor<'_>, descend: bool) -> bool {
    advance_cursor_within(cursor, descend, None, || {})
}

/// Preorder step that never leaves `stop` (a node id the walk ends at) and reports each ascent to `on_ascend`.
#[inline]
pub(crate) fn advance_cursor_within(
    cursor: &mut tree_sitter::TreeCursor<'_>,
    descend: bool,
    stop: Option<usize>,
    mut on_ascend: impl FnMut(),
) -> bool {
    if descend && cursor.goto_first_child() {
        return true;
    }
    loop {
        if Some(cursor.node().id()) == stop {
            return false;
        }
        if cursor.goto_next_sibling() {
            return true;
        }
        if !cursor.goto_parent() {
            return false;
        }
        on_ascend();
    }
}

/// Ancestors of `node` from its parent up to the root.
pub(crate) fn ancestors(node: Syntax<'_>) -> impl Iterator<Item = Syntax<'_>> {
    std::iter::successors(node.parent(), |n| n.parent())
}
