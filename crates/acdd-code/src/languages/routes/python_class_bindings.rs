use super::bindings::{LexicalBindings, RouteContext};
use std::collections::HashMap;
use tree_sitter::Node as Syntax;

/// Collect only the writes needed by Python class consumers during the main walk.
#[cfg(feature = "lang-python")]
pub(crate) struct PythonClassBindings<'source, 'tree> {
    root: Syntax<'tree>,
    source: &'source str,
    module: crate::languages::programming::python::lexical::BindingWriteCollector<'source, 'tree>,
    class: Option<(
        Syntax<'tree>,
        crate::languages::programming::python::lexical::BindingWriteCollector<'source, 'tree>,
    )>,
    classes: HashMap<
        usize,
        (
            usize,
            crate::languages::programming::python::lexical::BindingWrites,
        ),
    >,
    collect_classes: bool,
}

#[cfg(feature = "lang-python")]
impl<'source, 'tree> PythonClassBindings<'source, 'tree> {
    pub(crate) fn new(root: Syntax<'tree>, source: &'source str, collect_classes: bool) -> Self {
        Self {
            root,
            source,
            module: crate::languages::programming::python::lexical::BindingWriteCollector::new(
                root, source,
            ),
            class: None,
            classes: HashMap::new(),
            collect_classes,
        }
    }

    pub(crate) fn observe(
        &mut self,
        node: Syntax<'tree>,
        node_kind: &'static str,
        ancestors: &[Syntax<'tree>],
        entering: bool,
    ) {
        if entering {
            self.module.enter(node, node_kind);
            if let Some((_, collector)) = &mut self.class {
                collector.enter(node, node_kind);
            } else if self.collect_classes
                && node_kind == "class_definition"
                && ancestors.last().copied().is_some_and(|parent| {
                    parent == self.root
                        || (parent.kind() == "decorated_definition"
                            && ancestors
                                .len()
                                .checked_sub(2)
                                .and_then(|idx| ancestors.get(idx).copied())
                                == Some(self.root))
                })
            {
                let mut collector =
                    crate::languages::programming::python::lexical::BindingWriteCollector::new(
                        node,
                        self.source,
                    );
                collector.enter(node, node_kind);
                self.class = Some((node, collector));
            }
        } else {
            self.module.exit();
            if self.class.as_ref().is_some_and(|(class, _)| *class == node) {
                let (class, collector) = self.class.take().expect("class collector exists");
                self.classes.insert(
                    class.start_position().row + 1,
                    (class.id(), collector.finish()),
                );
            } else if let Some((_, collector)) = &mut self.class {
                collector.exit();
            }
        }
    }

    pub(crate) fn finish(self) -> RouteContext {
        let mut lexical = LexicalBindings {
            root: self.root.id(),
            python_module: true,
            ..LexicalBindings::default()
        };
        lexical
            .python_writes
            .insert(self.root.id(), self.module.finish());
        for (line, (id, writes)) in self.classes {
            lexical.python_class_lines.insert(line, id);
            lexical.python_writes.insert(id, writes);
        }
        RouteContext {
            root: self.root.id(),
            lexical,
            ..RouteContext::default()
        }
    }
}
