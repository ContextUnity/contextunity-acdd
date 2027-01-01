use acdd_code::linker::value_flow::types::ValueFlowLookup;
use acdd_code::linker::value_flow::{
    SemanticLimits, SemanticResolver, Symbol, SymbolRole, TypeTarget, ValueFlowIndex,
};
use acdd_code::{
    models::{Facts, Node},
    semantic::types::{
        model::{BindingFact, ValueExpr, ValueFlowFacts},
        primitives::{SourcePosition, TypeExpr},
    },
};
use std::collections::BTreeMap;

struct BuiltinResolver;

impl<'a> SemanticResolver<'a> for BuiltinResolver {
    fn resolve_symbol(
        &self,
        _scope: &'a Node,
        name: &str,
        _at: SourcePosition,
        _role: SymbolRole,
    ) -> Symbol<'a> {
        Symbol::Type(TypeTarget::Builtin(name.into()))
    }
}

#[test]
fn replay_preserves_duplicate_positions_and_strict_source_order() {
    let position = |line, column| SourcePosition { line, column };
    let binding = |name: &str, line, column, type_name: &str| BindingFact {
        name: name.into(),
        position: position(line, column),
        value: ValueExpr::Annotated {
            type_expr: TypeExpr::Named {
                name: type_name.into(),
            },
        },
        conditional: false,
    };
    let flow = ValueFlowFacts {
        bindings: vec![
            binding("value", 2, 0, "str"),
            binding("value", 2, 0, "int"),
            binding("value", 4, 0, "str"),
            binding("value", 6, 0, "int"),
            binding("ordered", 7, 8, "str"),
            BindingFact {
                name: "ordered".into(),
                position: position(7, 20),
                value: ValueExpr::Unknown,
                conditional: false,
            },
        ],
        ..Default::default()
    };
    let owner = Node {
        native_semantic: None,
        id: "owner".into(),
        kind: acdd_code::models::tags::NodeKind::Function,
        name: "owner".into(),
        qualname: "owner".into(),
        path: "test.py".into(),
        line: 1,
        end_line: 8,
        is_test: true,
        language: acdd_code::models::tags::LanguageId::Python,
        generated: false,
        details: serde_json::json!({"value_flow": flow}),
    };
    let mut all = BTreeMap::new();
    all.insert(
        owner.path.clone(),
        Facts {
            nodes: vec![owner],
            ..Default::default()
        },
    );
    let owner = &all["test.py"].nodes[0];
    let index = ValueFlowIndex::build(&all, &BuiltinResolver);
    assert!(matches!(
        index.lookup(owner, "value", position(3, 0), None),
        Some(TypeTarget::Unknown)
    ));
    assert!(
        matches!(index.lookup(owner, "value", position(5, 0), None), Some(TypeTarget::Builtin(name)) if name == "str")
    );
    assert!(
        matches!(index.lookup(owner, "value", position(7, 0), None), Some(TypeTarget::Builtin(name)) if name == "int")
    );
    assert!(matches!(
        index.lookup(owner, "ordered", position(7, 8), None),
        Some(TypeTarget::Unknown)
    ));
    assert!(matches!(
        index.lookup(owner, "ordered", position(7, 19), None),
        Some(TypeTarget::Builtin(name)) if name == "str"
    ));
    assert!(matches!(
        index.lookup(owner, "ordered", position(7, 21), None),
        Some(TypeTarget::Unknown)
    ));
}

#[test]
fn semantic_limits_reject_excessive_or_invalid_facts() {
    let facts = ValueFlowFacts {
        bindings: vec![BindingFact {
            name: "value".into(),
            position: SourcePosition { line: 1, column: 0 },
            value: ValueExpr::Annotated {
                type_expr: TypeExpr::Named { name: "str".into() },
            },
            conditional: false,
        }],
        ..ValueFlowFacts::default()
    };
    let owner = Node {
        native_semantic: None,
        id: "owner".into(),
        kind: acdd_code::models::tags::NodeKind::Function,
        name: "owner".into(),
        qualname: "owner".into(),
        path: "limits.py".into(),
        line: 1,
        end_line: 3,
        is_test: true,
        language: acdd_code::models::tags::LanguageId::Python,
        generated: false,
        details: serde_json::json!({"value_flow": facts}),
    };
    let all = BTreeMap::from([(
        owner.path.clone(),
        Facts {
            nodes: vec![owner],
            ..Default::default()
        },
    )]);
    let owner = &all["limits.py"].nodes[0];
    let default_index = ValueFlowIndex::build(&all, &BuiltinResolver);
    assert!(matches!(
        default_index.lookup(owner, "value", SourcePosition { line: 2, column: 0 }, None),
        Some(TypeTarget::Builtin(name)) if name == "str"
    ));

    let bounded_index = ValueFlowIndex::build_with_limits(
        &all,
        &BuiltinResolver,
        SemanticLimits {
            facts_per_scope: 0,
            ..SemanticLimits::default()
        },
    );
    assert!(!matches!(
        bounded_index.lookup(owner, "value", SourcePosition { line: 2, column: 0 }, None),
        Some(TypeTarget::Builtin(_))
    ));

    let mut invalid = all.clone();
    let owner = &mut invalid.get_mut("limits.py").unwrap().nodes[0];
    let mut facts: ValueFlowFacts =
        serde_json::from_value(owner.details["value_flow"].clone()).unwrap();
    facts.bindings[0].position.line = 0;
    owner.details["value_flow"] = serde_json::to_value(facts).unwrap();
    let invalid_index = ValueFlowIndex::build(&invalid, &BuiltinResolver);
    let owner = &invalid["limits.py"].nodes[0];
    assert!(!matches!(
        invalid_index.lookup(owner, "value", SourcePosition { line: 2, column: 0 }, None),
        Some(TypeTarget::Builtin(_))
    ));
}

#[test]
fn named_type_aliases_resolve_with_cycle_and_depth_guards() {
    fn alias(name: &str, rhs: &str) -> Node {
        Node {
            native_semantic: None,
            id: name.into(),
            kind: acdd_code::models::tags::NodeKind::Type,
            name: name.into(),
            qualname: name.into(),
            path: "test.py".into(),
            line: 1,
            end_line: 1,
            is_test: true,
            language: acdd_code::models::tags::LanguageId::Python,
            generated: false,
            details: serde_json::json!({"value_flow": {"alias_type": {"kind": "named", "name": rhs}}}),
        }
    }
    struct Resolver<'a> {
        nodes: Vec<&'a Node>,
    }
    impl<'a> SemanticResolver<'a> for Resolver<'a> {
        fn resolve_symbol(
            &self,
            _scope: &'a Node,
            name: &str,
            _at: SourcePosition,
            _role: SymbolRole,
        ) -> Symbol<'a> {
            if name == "str" {
                return Symbol::Type(TypeTarget::Builtin("str".into()));
            }
            self.nodes
                .iter()
                .find(|node| node.name == name)
                .map_or(Symbol::Unknown, |node| {
                    Symbol::Type(TypeTarget::Local(node))
                })
        }
    }
    let all = BTreeMap::from([(
        "test.py".to_owned(),
        Facts {
            nodes: vec![
                alias("First", "Second"),
                alias("Second", "str"),
                alias("Loop", "Loop"),
            ],
            ..Default::default()
        },
    )]);
    let nodes = &all["test.py"].nodes;
    let first = &nodes[0];
    let resolver = Resolver {
        nodes: nodes.iter().collect(),
    };
    let at = SourcePosition { line: 3, column: 0 };
    let named = |name: &str| TypeExpr::Named { name: name.into() };
    let resolve = |expression, limits| {
        let index = ValueFlowIndex::build_with_limits(&all, &resolver, limits);
        index.resolve_value(
            first,
            &ValueExpr::Annotated {
                type_expr: expression,
            },
            at,
            &resolver,
        )
    };
    assert!(matches!(
        resolve(named("First"), SemanticLimits::default()),
        TypeTarget::Builtin(name) if name == "str"
    ));
    assert!(matches!(
        resolve(named("Loop"), SemanticLimits::default()),
        TypeTarget::Unknown
    ));
    assert!(matches!(
        resolve(
            named("First"),
            SemanticLimits {
                alias_depth: 1,
                ..SemanticLimits::default()
            }
        ),
        TypeTarget::Unknown
    ));
    let wrapper = TypeExpr::Applied {
        base: "Optional".into(),
        args: vec![named("str")],
    };
    assert!(matches!(
        resolve(wrapper, SemanticLimits::default()),
        TypeTarget::Unknown
    ));
}

#[test]
fn inferred_factory_returns_relink_bindings_and_leave_cycles_unknown() {
    fn node(name: &str, kind: &str, line: usize, flow: ValueFlowFacts) -> Node {
        Node {
            native_semantic: None,
            id: name.into(),
            kind: acdd_code::models::tags::NodeKind::parse(kind).expect("valid node kind"),
            name: name.into(),
            qualname: name.into(),
            path: "test.py".into(),
            line,
            end_line: line + 1,
            is_test: true,
            language: acdd_code::models::tags::LanguageId::Python,
            generated: false,
            details: serde_json::json!({"value_flow": flow}),
        }
    }
    struct Resolver<'a>(&'a [Node]);
    impl<'a> SemanticResolver<'a> for Resolver<'a> {
        fn resolve_symbol(
            &self,
            _scope: &'a Node,
            name: &str,
            _at: SourcePosition,
            role: SymbolRole,
        ) -> Symbol<'a> {
            let Some(node) = self.0.iter().find(|node| node.name == name) else {
                return Symbol::Unknown;
            };
            match role {
                SymbolRole::Type | SymbolRole::Constructor
                    if node.kind == acdd_code::models::tags::NodeKind::Class =>
                {
                    Symbol::Type(TypeTarget::Local(node))
                }
                SymbolRole::Callable
                    if node.kind == acdd_code::models::tags::NodeKind::Function =>
                {
                    Symbol::Callable(node)
                }
                _ => Symbol::Unknown,
            }
        }
    }
    let position = |line| SourcePosition { line, column: 0 };
    let returning = |name: &str, line| {
        let framework = acdd_code::semantic::types::model::FrameworkScopeFacts {
            return_value: Some(ValueExpr::Call {
                callee: name.into(),
                site: None,
            }),
            return_position: Some(position(line)),
            ..Default::default()
        };
        ValueFlowFacts {
            framework: Some(Box::new(framework)),
            ..Default::default()
        }
    };
    let nodes = vec![
        node("wrapper", "function", 1, returning("maker", 2)),
        node("maker", "function", 3, returning("Worker", 4)),
        node("Worker", "class", 5, ValueFlowFacts::default()),
        node("cycle_a", "function", 7, returning("cycle_b", 8)),
        node("cycle_b", "function", 9, returning("cycle_a", 10)),
        node(
            "use",
            "function",
            11,
            ValueFlowFacts {
                bindings: vec![BindingFact {
                    name: "client".into(),
                    position: position(12),
                    value: ValueExpr::Call {
                        callee: "wrapper".into(),
                        site: None,
                    },
                    conditional: false,
                }],
                ..Default::default()
            },
        ),
        node(
            "explicit_unknown",
            "function",
            14,
            ValueFlowFacts {
                return_type: Some(TypeExpr::Unknown),
                ..returning("Worker", 15)
            },
        ),
    ];
    let mut all = BTreeMap::new();
    all.insert(
        "test.py".into(),
        Facts {
            nodes,
            ..Default::default()
        },
    );
    let nodes = &all["test.py"].nodes;
    let index = ValueFlowIndex::build(&all, &Resolver(nodes));
    assert!(
        matches!(index.return_type(&nodes[0], None), Some(TypeTarget::Local(node)) if node.name == "Worker")
    );
    assert!(
        matches!(index.lookup(&nodes[5], "client", position(13), None), Some(TypeTarget::Local(node)) if node.name == "Worker")
    );
    assert!(matches!(
        index.return_type(&nodes[3], None),
        Some(TypeTarget::Unknown)
    ));
    assert!(matches!(
        index.return_type(&nodes[4], None),
        Some(TypeTarget::Unknown)
    ));
    assert!(matches!(
        index.return_type(&nodes[6], None),
        Some(TypeTarget::Unknown)
    ));
}

#[test]
fn ordinary_typescript_class_call_is_not_a_constructor() {
    struct Resolver<'a>(&'a Node);
    impl<'a> SemanticResolver<'a> for Resolver<'a> {
        fn resolve_symbol(
            &self,
            _scope: &'a Node,
            _name: &str,
            _at: SourcePosition,
            _role: SymbolRole,
        ) -> Symbol<'a> {
            Symbol::Type(TypeTarget::Local(self.0))
        }
    }
    let class = Node {
        native_semantic: None,
        id: "Worker".into(),
        kind: acdd_code::models::tags::NodeKind::Class,
        name: "Worker".into(),
        qualname: "Worker".into(),
        path: "test.ts".into(),
        line: 1,
        end_line: 2,
        is_test: true,
        language: acdd_code::models::tags::LanguageId::Typescript,
        generated: false,
        details: serde_json::Value::Null,
    };
    let mut all = BTreeMap::new();
    all.insert(
        class.path.clone(),
        Facts {
            nodes: vec![class],
            ..Default::default()
        },
    );
    let class = &all["test.ts"].nodes[0];
    let resolver = Resolver(class);
    let index = ValueFlowIndex::build(&all, &resolver);
    let at = SourcePosition { line: 3, column: 0 };
    assert!(index
        .type_of_expression_tracked(class, "Worker", at, &resolver, None)
        .is_none());
    assert!(matches!(
        index.resolve_value(
            class,
            &ValueExpr::Call {
                callee: "Worker".into(),
                site: None,
            },
            at,
            &resolver
        ),
        TypeTarget::Unknown
    ));
    assert!(
        matches!(index.resolve_value(class, &ValueExpr::Construct { callee: "Worker".into() }, at, &resolver), TypeTarget::Local(node) if node.id == "Worker")
    );
}

#[test]
#[cfg(all(
    feature = "lang-rust",
    feature = "lang-python",
    feature = "lang-typescript"
))]
fn local_binding_mutates_stay_distinct_from_shadowed_calls_across_languages() {
    use acdd_code::{ast, models::Reference};

    let cases = [
        (
            "lib.rs",
            "rust",
            "struct Counter { count: i32 }\nimpl Counter { fn inc(&mut self) { self.count += 1; } }\nfn run() {}\nfn driver(run: usize, mut local: i32) { local += 1; run(); }\n",
            "self.count",
            None,
        ),
        (
            "service.py",
            "python",
            "class Counter:\n    count = 0\n    def inc(self): self.count += 1\ndef run(): pass\ndef driver(run, local):\n    local = 1\n    run()\ndef free_mut(self): self.count = 2\n",
            "self.count",
            Some(("free_mut", "self.count")),
        ),
        (
            "service.ts",
            "typescript",
            "class Counter { count = 0; inc() { this.count += 1; } }\nfunction run() {}\nfunction driver(run: unknown, local: number) { local = 1; run(); }\nfunction free_mut() { const self = { count: 0 }; self.count = 2; }\n",
            "this.count",
            Some(("free_mut", "self.count")),
        ),
    ];

    for (path, lang, source, real_field_expr, extracted_local_member) in cases {
        let mut facts = ast::extract(path, lang, source).unwrap();
        assert!(facts.errors.is_empty(), "{lang}: {:?}", facts.errors);
        let driver = facts
            .nodes
            .iter()
            .find(|n| n.name == "driver")
            .unwrap()
            .clone();
        facts.references.push(Reference {
            source: driver.id.clone(),
            expression: "local".into(),
            kind: "mutates".into(),
            line: driver.line,
            column: 4,
            dynamic: false,
            alias: None,
            module: None,
            receiver_hint: None,
            in_loop: false,
        });
        let all = BTreeMap::from([(path.to_owned(), facts)]);
        let graph = crate::common::link_facts(&all);

        assert!(
            graph.edges.iter().any(|e| {
                e.kind == "mutates"
                    && e.evidence == real_field_expr
                    && all[path]
                        .nodes
                        .iter()
                        .any(|n| n.id == e.dst && n.name == "count")
            }),
            "{lang}: missing real field mutates edge: {:#?}",
            graph.edges
        );
        assert!(
            graph.coverage.iter().any(|r| {
                r.expression == "run" && r.status == "unresolved" && r.evidence.is_empty()
            }) && !graph
                .coverage
                .iter()
                .any(|r| r.expression == "local" && r.status == "unresolved"),
            "{lang}: shadowed call vs local Mutates coverage mismatch: {:#?}",
            graph.coverage
        );
        if let Some((owner_name, expr)) = extracted_local_member {
            let line = all[path]
                .nodes
                .iter()
                .find(|n| n.name == owner_name)
                .unwrap()
                .line;
            assert!(
                !graph
                    .coverage
                    .iter()
                    .any(|r| r.expression == expr && r.line >= line && r.status == "unresolved"),
                "{lang}: extracted local {expr} Mutates unresolved: {:#?}",
                graph.coverage
            );
        }
    }

    let ref_source = r#"
mod sub {
    pub fn mod_helper(_v: &i32) -> i32 { 1 }
}
struct Holder<'a> { item: &'a i32 }
struct FnHolder { cb: &'static fn(&i32) -> i32 }
struct FnMutHolder<'a> { cb: &'a mut fn(&i32) -> i32 }
fn helper(v: &i32) -> i32 { *v }
fn shadow() {}
fn mut_shadow() {}
fn let_shadow() {}
fn same_line_shadow() -> i32 { 1 }
fn block_shadow(_v: &i32) -> i32 { 1 }
fn if_shadow(_v: &i32) -> i32 { 1 }
fn while_shadow(_v: &i32) -> i32 { 1 }
fn for_shadow(_v: &i32) -> i32 { 1 }
fn match_shadow(_v: &i32) -> i32 { 1 }
fn closure_shadow(_v: &i32) -> i32 { 1 }
fn take(_a: &i32, _b: &mut i32, _h: Holder<'_>, _s: &[&i32]) {}
fn apply(f: fn(&i32) -> i32, x: &i32) -> i32 { f(x) }
fn apply_mut(f: &mut fn(&i32) -> i32, x: &i32) -> i32 { f(x) }
fn driver(
    param: i32,
    mut local: i32,
    shadow: i32,
    mut mut_shadow: i32,
    items: Vec<i32>,
    opt: Option<i32>,
    mut iter_opts: Vec<Option<i32>>,
) {
    let let_shadow = 42;
    let same_line_shadow = same_line_shadow(); take(&same_line_shadow, &mut local, Holder { item: &same_line_shadow }, &[&same_line_shadow]);
    take(&param, &mut local, Holder { item: &local }, &[&param]);
    take(&shadow, &mut mut_shadow, Holder { item: &shadow }, &[&mut mut_shadow]);
    take(&let_shadow, &mut local, Holder { item: &let_shadow }, &[&let_shadow]);
    {
        let block_shadow = 1;
        take(&block_shadow, &mut local, Holder { item: &block_shadow }, &[&block_shadow]);
    }
    let _ = apply(&block_shadow, &param);
    if let Some(if_shadow) = opt {
        take(&if_shadow, &mut local, Holder { item: &if_shadow }, &[&if_shadow]);
    }
    let _ = apply(&if_shadow, &param);
    while let Some(Some(while_shadow)) = iter_opts.pop() {
        take(&while_shadow, &mut local, Holder { item: &while_shadow }, &[&while_shadow]);
    }
    let _ = apply_mut(&mut while_shadow, &param);
    for for_shadow in &items {
        take(for_shadow, &mut local, Holder { item: for_shadow }, &[for_shadow]);
    }
    let _ = apply(&for_shadow, &param);
    match opt {
        Some(match_shadow) => take(&match_shadow, &mut local, Holder { item: &match_shadow }, &[&match_shadow]),
        None => {}
    }
    let _ = apply(&match_shadow, &param);
    items.iter().for_each(|closure_shadow| {
        take(closure_shadow, &mut local, Holder { item: closure_shadow }, &[closure_shadow]);
    });
    let _ = apply(&closure_shadow, &param);
    let _ = items.iter().map(helper);
    let _ = items.iter().map(&helper);
    let _ = items.iter().map(&mut helper);
    let _ = apply(helper, &param);
    let _ = apply(&helper, &local);
    let _ = apply_mut(&mut helper, &local);
    let _ = FnHolder { cb: &helper };
    let _ = FnMutHolder { cb: &mut helper };
    let _ = [&helper];
    let _ = [&mut helper];
    let _ = apply(sub::mod_helper, &param);
    let _ = apply(&sub::mod_helper, &local);
    let _ = apply_mut(&mut sub::mod_helper, &local);
    let _ = FnHolder { cb: &sub::mod_helper };
    let _ = FnMutHolder { cb: &mut sub::mod_helper };
    let _ = [&sub::mod_helper];
    let _ = [&mut sub::mod_helper];
}
"#;
    let ref_facts = ast::extract("refs.rs", "rust", ref_source).unwrap();
    assert!(ref_facts.errors.is_empty(), "{:?}", ref_facts.errors);
    for non_declared in ["param", "local"] {
        assert!(
            !ref_facts.references.iter().any(|r| {
                r.kind == "calls"
                    && r.expression == non_declared
                    && !matches!(
                        r.receiver_hint,
                        Some(acdd_code::models::ReceiverHint::ValuePosition)
                    )
            }),
            "non-declared `{non_declared}` must not emit a plain calls reference: {:#?}",
            ref_facts.references
        );
    }
    let node_id = |name: &str| {
        ref_facts
            .nodes
            .iter()
            .find(|n| n.name == name)
            .unwrap_or_else(|| panic!("missing node `{name}`"))
            .id
            .clone()
    };
    let expected_call_counts: Vec<(&str, usize)> = vec![
        ("shadow", 0),
        ("mut_shadow", 0),
        ("let_shadow", 0),
        ("same_line_shadow", 1),
        ("block_shadow", 1),
        ("if_shadow", 1),
        ("while_shadow", 1),
        ("for_shadow", 1),
        ("match_shadow", 1),
        ("closure_shadow", 1),
        // 6 call-arg `possible_calls` + 4 struct/array `references`.
        ("helper", 6),
        // 3 call-arg `possible_calls` + 4 struct/array `references`.
        ("mod_helper", 3),
    ];
    let expected_ids: Vec<_> = expected_call_counts
        .iter()
        .map(|(name, expected)| (*name, node_id(name), *expected))
        .collect();
    let ref_graph = crate::common::link_facts(&BTreeMap::from([("refs.rs".to_owned(), ref_facts)]));
    assert!(
        !ref_graph.coverage.iter().any(|r| {
            matches!(
                r.expression.as_str(),
                "param" | "local" | "shadow" | "mut_shadow" | "let_shadow"
            ) || (r.status == "unresolved"
                && matches!(
                    r.expression.as_str(),
                    "same_line_shadow"
                        | "block_shadow"
                        | "if_shadow"
                        | "while_shadow"
                        | "for_shadow"
                        | "match_shadow"
                        | "closure_shadow"
                ))
        }),
        "shadowed data refs must not produce call coverage rows: {:#?}",
        ref_graph.coverage
    );
    for (name, id, expected) in expected_ids {
        let count = |kind: &str| {
            ref_graph
                .edges
                .iter()
                .filter(|e| e.kind == kind && e.dst == id)
                .count()
        };
        // Only `same_line_shadow` is invoked; the others are passed as values.
        let expected = if name == "same_line_shadow" {
            (expected, 0)
        } else {
            (0, expected)
        };
        assert_eq!(
            (count("calls"), count("possible_calls")),
            expected,
            "unexpected (calls, possible_calls) edges for `{name}`: {:#?}",
            ref_graph.edges
        );
    }
}

fn link_sources(
    sources: &[(&str, &str, &str)],
) -> (BTreeMap<String, Facts>, acdd_code::models::Graph) {
    let files: BTreeMap<String, Facts> = sources
        .iter()
        .map(|(path, lang, source)| {
            let facts = acdd_code::ast::extract(path, lang, source).unwrap();
            assert!(facts.errors.is_empty(), "{path}: {:?}", facts.errors);
            ((*path).to_owned(), facts)
        })
        .collect();
    let graph = crate::common::link_facts(&files);
    (files, graph)
}

/// Resolves `edges` of `kind` to sorted `(source name, target name or `Owner.field` tail)` pairs.
fn edge_pairs(
    files: &BTreeMap<String, Facts>,
    graph: &acdd_code::models::Graph,
    kind: &str,
) -> Vec<(String, String)> {
    let node = |id: &str| {
        files
            .values()
            .flat_map(|facts| &facts.nodes)
            .find(|n| n.id == id)
            .unwrap_or_else(|| panic!("missing node {id}"))
    };
    let mut pairs: Vec<_> = graph
        .edges
        .iter()
        .filter(|e| e.kind == kind)
        .map(|e| {
            let tail: Vec<_> = node(&e.dst).qualname.rsplit('.').take(2).collect();
            let target = if kind == "mutates" {
                format!("{}.{}", tail[1], tail[0])
            } else {
                tail[0].to_owned()
            };
            (node(&e.src).name.clone(), target)
        })
        .collect();
    pairs.sort();
    pairs.dedup();
    pairs
}

#[test]
#[cfg(all(
    feature = "lang-rust",
    feature = "lang-python",
    feature = "lang-typescript"
))]
fn cross_type_field_writes_bind_to_owner_fields_and_unknown_receivers_stay_quiet() {
    // Every language binds writer -> owning-type field by receiver type, keeps same-named fields of
    // other types apart, and leaves untyped/unknown receivers edge-less without unresolved coverage.
    let cases = [
        (
            "lib.rs",
            "rust",
            "pub struct Acc { pub balance: i64, pub items: Vec<i64>, pub obj: Item, pub list: Vec<Item>, pub map: std::collections::HashMap<i32, i64>, pub v: Vec<i64>, pub opt: Option<Item>, pub items_by_id: std::collections::HashMap<i32, Item> }\n\
             pub struct Item { pub name: i64 }\n\
             impl Acc { pub fn deposit(&mut self, n: i64) { self.balance += n; } }\n\
             pub struct Other { pub balance: i64 }\n\
             pub fn plain(a: &mut Acc) { a.balance = 1; }\n\
             pub fn other(o: &mut Other) { o.balance = 2; }\n\
             pub fn method(a: &mut Acc) { a.items.push(1); }\n\
             pub fn unknown(x: &mut External) { x.balance = 3; }\n\
             pub fn shadow(a: &mut Acc) { let a = Other { balance: 0 }; a.balance = 1; }\n\
             pub fn before(a: &mut Acc) { a.balance = 1; let a = Other { balance: 0 }; let _ = a.balance; }\n\
             pub fn blockshadow(a: &mut Acc) { { let a = Other { balance: 0 }; a.balance = 1; } a.items.push(2); }\n\
             pub fn iflet(a: &mut Acc, o: Option<Other>) { if let Some(mut a) = o { a.balance = 1; } a.items.push(3); }\n\
             pub fn matcharm(a: &mut Acc, o: Option<Other>) { match o { Some(mut a) => a.balance = 1, None => {} } a.items.push(4); }\n\
             pub fn forloop(a: &mut Acc, v: Vec<Other>) { for mut a in v { a.balance = 1; } a.items.push(5); }\n\
             pub fn nested(a: &mut Acc) { a.obj.name = 1; }\n\
             pub fn indexed(a: &mut Acc) { a.list[0].name = 1; }\n\
             pub fn multiline(a: &mut Acc) { a.obj\n    .name = 1; }\n\
             pub fn getmut(a: &mut Acc) { *a.map.get_mut(&1).unwrap() = 5; }\n\
             pub fn itermut(a: &mut Acc) { for x in a.v.iter_mut() { *x = 2; } }\n\
             pub fn entry_default(a: &mut Acc) { *a.map.entry(1).or_default() += 1; }\n\
             pub fn entry_insert(a: &mut Acc) { a.map.entry(1).or_insert(2); }\n\
             pub fn as_mut_store(a: &mut Acc) { a.opt.as_mut().unwrap().name = 1; }\n\
             pub fn get_mut_store(a: &mut Acc) { a.items_by_id.get_mut(&1).unwrap().name = 1; }\n\
             pub fn mut_payload(a: &mut Acc) { if let Some(mut row) = a.opt.as_mut() { row.name = 1; } }\n\
             pub fn mut_iter(a: &mut Acc) { for mut item in a.list.iter_mut() { item.name = 1; } }\n\
             pub fn map_values(a: &mut Acc) { for it in a.items_by_id.values_mut() { it.name = 1; } }\n\
             pub fn closure_typed(a: &mut Acc) { let f = |a: &mut Acc| a.balance = 1; f(a); }\n\
             pub fn owned_copy(a: &mut Acc) { let mut c = a.obj; c.name = 1; }\n\
             pub fn owned_clone(a: &mut Acc) { let mut c = a.list.clone(); c[0].name = 1; let mut d = a.obj.clone(); d.name = 2; let mut e = a.list.clone().clone(); e[0].name = 3; }\n\
             pub fn untyped_store(x: &mut External) { x.opt.as_mut().unwrap().name = 1; x.m.get_mut(&1).unwrap().name = 1; }\n\
             pub fn direct_opt(o: &mut Option<Item>) { o.as_mut().unwrap().name = 1; }\n\
             pub fn direct_map(m: &mut std::collections::HashMap<i32, Item>) { m.get_mut(&1).unwrap().name = 1; }\n\
             pub fn direct_payload(o: &mut Option<Item>) { if let Some(mut row) = o.as_mut() { row.name = 1; } }\n\
             pub fn direct_iter(v: &mut Vec<Item>) { for mut item in v.iter_mut() { item.name = 1; } }\n\
             pub fn direct_local() { let mut o: Option<Item> = None; o.as_mut().unwrap().name = 1; }\n\
             pub fn same_line(o: &mut Option<Item>) { o.as_mut().unwrap().name = 1; let mut o: Option<Other> = None; }\n\
             pub fn bare_reads(a: &mut Acc) { let _ = (a.map.get_mut(&1), a.v.iter_mut(), a.map.entry(1)); }\n\
             pub fn read(a: &Acc) -> i64 { a.balance }\n",
            &[
                ("as_mut_store", "Item.name"),
                ("before", "Acc.balance"),
                ("blockshadow", "Acc.items"),
                ("closure_typed", "Acc.balance"),
                ("deposit", "Acc.balance"),
                ("direct_iter", "Item.name"),
                ("direct_map", "Item.name"),
                ("direct_opt", "Item.name"),
                ("direct_payload", "Item.name"),
                ("entry_default", "Acc.map"),
                ("entry_insert", "Acc.map"),
                ("forloop", "Acc.items"),
                ("get_mut_store", "Item.name"),
                ("getmut", "Acc.map"),
                ("iflet", "Acc.items"),
                ("indexed", "Item.name"),
                ("itermut", "Acc.v"),
                ("map_values", "Item.name"),
                ("matcharm", "Acc.items"),
                ("method", "Acc.items"),
                ("multiline", "Item.name"),
                ("mut_iter", "Item.name"),
                ("mut_payload", "Item.name"),
                ("nested", "Item.name"),
                ("other", "Other.balance"),
                ("plain", "Acc.balance"),
                ("same_line", "Item.name"),
            ][..],
        ),
        (
            "acc.py",
            "python",
            "class Acc:\n    balance = 0\n    items = []\n    declared: int\n    valued: int = 1\n    def deposit(self, n):\n        self.balance += n\n\
             class Other:\n    balance = 0\n\
             def plain(a: Acc):\n    a.balance = 1\n\
             def other(o: Other):\n    o.balance = 2\n\
             def method(a: Acc):\n    a.items.append(1)\n\
             def shadow(a: Acc):\n    a = Other()\n    a.balance = 1\n\
             def untyped(x):\n    x.balance = 3\n\
             def read(a: Acc):\n    return a.balance\n",
            &[
                ("Acc", "Acc.balance"),
                ("Acc", "Acc.items"),
                ("Acc", "Acc.valued"),
                ("Other", "Other.balance"),
                ("deposit", "Acc.balance"),
                ("method", "Acc.items"),
                ("other", "Other.balance"),
                ("plain", "Acc.balance"),
            ][..],
        ),
        (
            "acc.ts",
            "typescript",
            "class Acc { balance = 0; items: number[] = [];\n  deposit(n: number) { this.balance += n; } }\n\
             class Other { balance = 0; }\n\
             function plain(a: Acc) { a.balance = 1; }\n\
             function other(o: Other) { o.balance = 2; }\n\
             function method(a: Acc) { a.items.push(1); }\n\
             function shadow(a: Acc) { a = new Other(); a.balance = 1; }\n\
             function untyped(x) { x.balance = 3; }\n\
             class T { static x = 0; static { this.x = 1; } }\n\
             function read(a: Acc) { return a.balance; }\n",
            &[
                ("T", "T.x"),
                ("deposit", "Acc.balance"),
                ("method", "Acc.items"),
                ("other", "Other.balance"),
                ("plain", "Acc.balance"),
            ][..],
        ),
    ];
    for (path, lang, source, expected) in cases {
        let (files, graph) = link_sources(&[(path, lang, source)]);
        let expected: Vec<(String, String)> = expected
            .iter()
            .map(|(w, f)| ((*w).to_owned(), (*f).to_owned()))
            .collect();
        assert_eq!(
            edge_pairs(&files, &graph, "mutates"),
            expected,
            "{lang}: {:#?}",
            graph.edges
        );
        assert!(
            !graph
                .coverage
                .iter()
                .any(|r| r.status == "unresolved" && r.expression.ends_with(".balance")),
            "{lang}: unbound field write must not add unresolved coverage: {:#?}",
            graph.coverage
        );
    }
}

#[test]
#[cfg(feature = "lang-rust")]
fn rust_functions_passed_as_values_emit_call_edges_without_phantoms() {
    let (files, graph) = link_sources(&[
        (
            "src/lib.rs",
            "rust",
            "mod glob;\nmod reader;\nmod row_decode;\n",
        ),
        (
            "src/row_decode.rs",
            "rust",
            "pub struct Row;\n\
             impl Row { pub fn parse(r: i32) -> i32 { r } }\n\
             pub fn decode_a(r: i32) -> i32 { r }\n\
             pub fn decode_b(r: i32) -> i32 { r }\n\
             pub fn decode_c(r: i32) -> i32 { r }\n\
             pub fn decode_d<T>(r: i32) -> i32 { r }\n\
             pub fn decode_e(r: i32) -> i32 { r }\n\
             pub fn decode_f(r: i32) -> i32 { r }\n",
        ),
        (
            "src/glob.rs",
            "rust",
            "use crate::row_decode::*;\n\
             use crate::row_decode::Row as row;\n\
             fn query(f: fn(i32) -> i32) -> i32 { f(1) }\n\
             pub fn globbed() -> i32 { query(decode_f) }\n\
             pub fn aliased() -> i32 { query(row) }\n",
        ),
        (
            "src/reader.rs",
            "rust",
            "use crate::row_decode::{self, decode_a, decode_b as alias_b, decode_e, Row, Row as row};\n\
             fn query(f: fn(i32) -> i32) -> i32 { f(1) }\n\
             pub fn run() -> i32 {\n\
                 query(decode_a)\n\
                     + query(alias_b)\n\
                     + query(row_decode::decode_c)\n\
                     + query(Row::parse)\n\
                     + query(row_decode::decode_d::<i64>)\n\
                     + query(unknown_helper)\n\
                     + [1].iter().map(|x| *x).map(decode_e).sum::<i32>()\n\
             }\n\
             pub struct S { decode_a: fn(i32) -> i32 }\n\
             pub fn shorthand() -> S { S { decode_a } }\n\
             pub fn turbofish() -> i32 { query(Row::<i64>::parse) }\n\
             pub fn fn_type_turbofish() -> i32 { query(Row::<fn() -> i32>::parse) }\n\
             pub fn const_turbofish() -> i32 { query(Row::<{ 4 >> 1 }>::parse) }\n\
             pub fn spaced_turbofish() -> i32 { query(Row:: <{ 4 >> 1 }> ::parse) }\n\
             pub fn newline_turbofish() -> i32 { query(Row::\n    <{ 4 >> 1 }>::parse) }\n\
             pub fn comment_turbofish() -> i32 { query(Row::</* > */ u8>::parse) }\n\
             pub fn nested_comment_turbofish() -> i32 { query(Row::</* outer /* inner */ > */ 2>::parse) }\n\
             pub fn string_const_turbofish() -> i32 { query(Row::<{ \"/*\".len() }>::parse) }\n\
             pub fn combinator_alias() -> i32 { [1].iter().map(row).sum::<i32>() }\n\
             pub fn shadowed() -> i32 {\n\
                 let decode_a = |x: i32| x;\n\
                 query(decode_a)\n\
             }\n",
        ),
    ]);
    let mut calls = edge_pairs(&files, &graph, "calls");
    assert!(calls.iter().all(|(_, dst)| dst == "query"), "{calls:#?}");
    // Function values are `possible_calls`; only `query` itself is invoked.
    calls.extend(edge_pairs(&files, &graph, "possible_calls"));
    calls.sort();
    let from = |writer: &str| -> Vec<&str> {
        calls
            .iter()
            .filter(|(src, _)| src == writer)
            .map(|(_, dst)| dst.as_str())
            .collect()
    };
    // Imported, aliased, path-qualified, associated and turbofish function values bind to their
    // definitions; an unresolvable name and a shadowing local add nothing beyond the `query` call.
    assert_eq!(
        from("run"),
        ["decode_a", "decode_b", "decode_c", "decode_d", "decode_e", "parse", "query"]
    );
    assert_eq!(from("shadowed"), ["query"], "{calls:#?}");
    // Struct shorthand fields emit `references` edges per LS-016 AC-1; call arguments emit `possible_calls`.
    let mut shorthand_refs: Vec<String> = edge_pairs(&files, &graph, "references")
        .into_iter()
        .filter(|(src, _)| src == "shorthand")
        .map(|(_, dst)| dst)
        .collect();
    shorthand_refs.sort();
    assert_eq!(shorthand_refs, ["S", "decode_a"]);
    assert_eq!(from("turbofish"), ["parse", "query"], "{calls:#?}");
    assert_eq!(from("fn_type_turbofish"), ["parse", "query"], "{calls:#?}");
    assert_eq!(from("const_turbofish"), ["parse", "query"], "{calls:#?}");
    assert_eq!(from("spaced_turbofish"), ["parse", "query"], "{calls:#?}");
    assert_eq!(from("newline_turbofish"), ["parse", "query"], "{calls:#?}");
    assert_eq!(from("comment_turbofish"), ["parse", "query"], "{calls:#?}");
    assert_eq!(
        from("nested_comment_turbofish"),
        ["parse", "query"],
        "{calls:#?}"
    );
    assert_eq!(
        from("string_const_turbofish"),
        ["parse", "query"],
        "{calls:#?}"
    );
    assert!(
        from("combinator_alias")
            .iter()
            .all(|n| !n.eq_ignore_ascii_case("row")),
        "{calls:#?}"
    );
    assert_eq!(from("globbed"), ["decode_f", "query"], "{calls:#?}");
    assert_eq!(from("aliased"), ["query"], "{calls:#?}");
}

#[test]
#[cfg(all(
    feature = "lang-rust",
    feature = "lang-python",
    feature = "lang-typescript"
))]
fn sharded_value_flow_seals_the_same_output_root_at_any_thread_count() {
    let workspace = crate::common::Workspace::new();
    // Declared collection and async results plus cross-file factories feed both sharded phases.
    for (path, text) in [
        (
            "src/lib.rs",
            "mod store;\nuse store::Store;\npub async fn load() -> Store { Store }\npub async fn run() { let item = load().await; item.save(); for s in all() { s.save(); } }\nfn all() -> Vec<Store> { Vec::new() }\n",
        ),
        (
            "src/store.rs",
            "pub struct Store;\nimpl Store { pub fn save(&self) {} }\n",
        ),
        (
            "app/repo.py",
            "class Repo:\n    def save(self):\n        pass\n\ndef make() -> Repo:\n    return Repo()\n\ndef every() -> list[Repo]:\n    return []\n",
        ),
        (
            "app/main.py",
            "from app.repo import every, make\n\ndef run():\n    make().save()\n    for repo in every():\n        repo.save()\n",
        ),
        (
            "web/api.ts",
            "export class Client { send() {} }\nexport async function connect(): Promise<Client> { return new Client(); }\nexport function pool(): Client[] { return []; }\n",
        ),
        (
            "web/main.ts",
            "import { connect, pool } from './api';\nexport async function run() { const c = await connect(); c.send(); for (const p of pool()) { p.send(); } }\n",
        ),
    ] {
        workspace.write(format!("source/{path}"), text);
    }
    let [serial, sharded] = [1, 4].map(|threads| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        pool.install(|| {
            acdd_code::pipeline::build(
                &workspace.path("source"),
                &workspace.path(format!("index-{threads}.sqlite")),
                None,
            )
            .unwrap()
        })
    });
    assert!(serial.files > 0);
    assert_eq!(serial.output_root, sharded.output_root);
}

#[test]
#[cfg(feature = "lang-python")]
fn parallel_value_flow_wavefront_parity_and_linker_timings() {
    use acdd_code::languages::dependency_registry::DependencyRegistry;
    use acdd_code::linker::link_compact_catalog_with_timings;
    use acdd_code::models::compact_graph::{CompactGraph, LinkerTimings};
    use acdd_code::semantic::typed_facts::{SymbolCatalog, TypedFacts};

    let assert_finite_timings = |timings: LinkerTimings| {
        for (name, ms) in [
            ("interner_ms", timings.interner_ms),
            ("namespace_ms", timings.namespace_ms),
            ("inheritance_ms", timings.inheritance_ms),
            ("semantic_context_ms", timings.semantic_context_ms),
            ("value_flow_ms", timings.value_flow_ms),
            ("resolve_ms", timings.resolve_ms),
            ("framework_ms", timings.framework_ms),
            ("merge_ms", timings.merge_ms),
        ] {
            assert!(ms.is_finite() && ms >= 0.0, "{name} was {ms}");
        }
    };

    let assert_populated_timings = |timings: LinkerTimings| {
        assert_finite_timings(timings);
        assert!(
            timings.value_flow_ms > 0.0 && timings.resolve_ms > 0.0,
            "expected populated non-zero value_flow_ms and resolve_ms, got {timings:?}"
        );
    };

    let dependencies = DependencyRegistry::default();
    let budget = 256 * 1024 * 1024;

    // 1. Empty and below-threshold catalogs succeed sequentially with finite LinkerTimings.
    let (empty_graph, empty_timings) =
        link_compact_catalog_with_timings(&SymbolCatalog::default(), None, &dependencies, budget);
    assert!(empty_graph.edges.is_empty());
    assert_finite_timings(empty_timings);

    // 1b. Isolated field-only multi-hop chain (no inferred-return changes) converges across rounds.
    {
        let mut fc = SymbolCatalog::default();
        let src = "class Store:\n    def save(self):\n        pass\nclass Holder:\n    def __init__(self, peer: Holder):\n        self.a = Store()\n        self.b = peer.a\n        self.c = peer.b\ndef use_chain(h: Holder):\n    item = h.c\n    item.save()\n";
        let facts = acdd_code::ast::extract("field_chain.py", "python", src).unwrap();
        assert!(facts.errors.is_empty(), "{:?}", facts.errors);
        fc.insert_typed("field_chain.py".into(), TypedFacts::from_public(facts));
        let (fc_graph, fc_timings) = link_compact_catalog_with_timings(&fc, None, &dependencies, budget);
        assert_populated_timings(fc_timings);
        assert!(
            fc_graph.edges.iter().any(|e| e.kind.as_str() == "calls"
                && e.evidence.as_str() == "item.save"
                && fc.files["field_chain.py"].facts.nodes.iter().any(|n| n.id == e.dst.as_ref() && n.qualname.ends_with("Store.save"))),
            "expected field-only 3-hop item.save -> Store.save: {:#?}",
            fc_graph.edges
        );
    }

    // 1c. Verify >= 1024 owner cutoff genuinely dispatches across Rayon worker threads while
    // below-cutoff stays serial on the calling thread.
    #[cfg(feature = "test-support")]
    {
        use std::{collections::HashSet, sync::Mutex, thread::ThreadId};
        struct ThreadProbe(Mutex<HashSet<ThreadId>>);
        impl<'a> SemanticResolver<'a> for ThreadProbe {
            fn resolve_symbol(&self, _: &'a Node, _: &str, _: SourcePosition, _: SymbolRole) -> Symbol<'a> {
                if self.0.lock().unwrap().insert(std::thread::current().id()) {
                    std::thread::yield_now();
                }
                Symbol::Unknown
            }
        }
        let make_probe_map = |count: usize| -> BTreeMap<String, Facts> {
            (0..count)
                .map(|i| {
                    let path = format!("probe_{i:04}.py");
                    let node = Node {
                        native_semantic: None,
                        id: format!("n_{i}"),
                        kind: acdd_code::models::tags::NodeKind::Function,
                        name: format!("f_{i}"),
                        qualname: format!("probe_{i:04}.f_{i}"),
                        path: path.clone(),
                        line: 1,
                        end_line: 2,
                        is_test: false,
                        language: acdd_code::models::tags::LanguageId::Python,
                        generated: false,
                        details: serde_json::json!({"value_flow": ValueFlowFacts {
                            return_type: Some(TypeExpr::Named { name: "Thing".into() }),
                            ..Default::default()
                        }}),
                    };
                    (path, Facts { nodes: vec![node], ..Default::default() })
                })
                .collect()
        };
        let pool4 = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap();
        let (small, large) = (make_probe_map(16), make_probe_map(1024));
        let (small_probe, large_probe) = (ThreadProbe(Mutex::default()), ThreadProbe(Mutex::default()));
        pool4.install(|| {
            let _ = ValueFlowIndex::build_parallel_from_map(&small, &small_probe);
            let _ = ValueFlowIndex::build_parallel_from_map(&large, &large_probe);
        });
        assert_eq!(small_probe.0.lock().unwrap().len(), 1, "below-cutoff must run serially");
        assert!(large_probe.0.lock().unwrap().len() > 1, ">= 1024 owners must dispatch across Rayon threads");
    }

    let build_catalog = |reverse_names: bool| -> SymbolCatalog {
        let pkg = |idx: usize, suffix: &str| {
            let tag = if reverse_names { 999 - idx } else { idx };
            format!("pkg_{tag:03}_{suffix}")
        };
        let mut catalog = SymbolCatalog::default();
        let insert_py = |catalog: &mut SymbolCatalog, module: &str, src: &str| {
            let path = format!("{module}.py");
            let facts = acdd_code::ast::extract(&path, "python", src).unwrap();
            assert!(facts.errors.is_empty(), "{path}: {:?}", facts.errors);
            catalog.insert_typed(path, TypedFacts::from_public(facts));
        };

        let store_mod = pkg(0, "store");
        let hop1_mod = pkg(1, "hop1");
        let hop2_mod = pkg(2, "hop2");
        let hop3_mod = pkg(3, "hop3");
        let holder_mod = pkg(4, "holder");
        let writer_mod = pkg(5, "writer");
        let consumer_mod = pkg(6, "consumer");

        insert_py(
            &mut catalog,
            &store_mod,
            "class Store:\n    def save(self):\n        pass\n\nclass Alt:\n    def save(self):\n        pass\n",
        );
        // 3-hop cross-file inferred return chain (requires > 1 Jacobi fixed-point iteration).
        insert_py(
            &mut catalog,
            &hop1_mod,
            &format!("from {store_mod} import Store\n\ndef make_hop1():\n    return Store()\n"),
        );
        insert_py(
            &mut catalog,
            &hop2_mod,
            &format!(
                "from {hop1_mod} import make_hop1\n\ndef make_hop2():\n    return make_hop1()\n"
            ),
        );
        insert_py(
            &mut catalog,
            &hop3_mod,
            &format!(
                "from {hop2_mod} import make_hop2\n\ndef make_hop3():\n    return make_hop2()\n"
            ),
        );
        // Cross-file class field populated from the inferred chain.
        insert_py(
            &mut catalog,
            &holder_mod,
            &format!(
                "from {hop3_mod} import make_hop3\n\nclass Holder:\n    def __init__(self):\n        s = make_hop3()\n        a = s\n        b = a\n        self.store = b\n\ndef get_holder_store(h: Holder):\n    return h.store\n"
            ),
        );
        // Second file writing to Holder.store with the same type (tests multi-owner field merge).
        insert_py(
            &mut catalog,
            &writer_mod,
            &format!(
                "from {holder_mod} import Holder\nfrom {hop2_mod} import make_hop2\n\ndef seed(h: Holder):\n    h.store = make_hop2()\n"
            ),
        );
        // Consumer exercising multi-hop return, field read, local alias chain, rebinds, and branch join.
        insert_py(
            &mut catalog,
            &consumer_mod,
            &format!(
                "from {holder_mod} import Holder, get_holder_store\nfrom {hop2_mod} import make_hop2\nfrom {hop3_mod} import make_hop3\nfrom {store_mod} import Alt\n\ndef run(flag):\n    h = Holder()\n    v0 = get_holder_store(h)\n    v1 = v0\n    v2 = v1\n    v2.save()\n    r = make_hop3()\n    r.save()\n    rebound = Alt()\n    rebound = make_hop3()\n    rebound.save()\n    consistent = make_hop3()\n    if flag:\n        consistent = make_hop2()\n    consistent.save()\n    if flag:\n        joined = make_hop3()\n    else:\n        joined = Alt()\n    joined.save()\n"
            ),
        );
        // Pad past the >= 1024 owner parallel wavefront threshold across independent files.
        for i in 0..260 {
            let m = pkg(10 + i, "pad");
            insert_py(
                &mut catalog,
                &m,
                &format!(
                    "from {hop2_mod} import make_hop2\n\ndef f0_{i}():\n    x = make_hop2()\n    return x\n\ndef f1_{i}():\n    y = f0_{i}()\n    y.save()\n\ndef f2_{i}():\n    pass\n"
                ),
            );
        }
        let owner_count: usize = catalog.files.values().map(|f| f.facts.nodes.len()).sum();
        assert!(
            owner_count >= 1024,
            "expected >= 1024 owners, got {owner_count}"
        );
        catalog
    };

    let canonical = build_catalog(false);
    let reversed = build_catalog(true);

    let run_in_pool = |threads: usize, catalog: &SymbolCatalog| -> (CompactGraph, LinkerTimings) {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        pool.install(|| link_compact_catalog_with_timings(catalog, None, &dependencies, budget))
    };

    let (graph_1t, timings_1t) = run_in_pool(1, &canonical);
    let (graph_4t, timings_4t) = run_in_pool(4, &canonical);
    let (graph_rev_4t, timings_rev_4t) = run_in_pool(4, &reversed);

    assert_populated_timings(timings_1t);
    assert_populated_timings(timings_4t);
    assert_populated_timings(timings_rev_4t);

    let edge_tuples = |graph: &CompactGraph| {
        graph
            .edges
            .iter()
            .map(|e| {
                (
                    e.src.as_ref().to_owned(),
                    e.dst.as_ref().to_owned(),
                    e.kind,
                    e.path.as_ref().to_owned(),
                    e.line,
                    e.evidence.as_str().to_owned(),
                    e.confidence,
                    e.in_loop,
                )
            })
            .collect::<Vec<_>>()
    };
    let coverage_tuples = |graph: &CompactGraph| {
        graph
            .coverage
            .iter()
            .map(|c| {
                (
                    c.path.as_ref().to_owned(),
                    c.line,
                    c.span,
                    c.expression.clone(),
                    c.status.as_str().to_owned(),
                    c.reason,
                    c.evidence.as_ref().to_owned(),
                    c.in_loop,
                )
            })
            .collect::<Vec<_>>()
    };

    // 2. 1-thread == 4-thread bit-identical CompactGraph edges & coverage.
    assert_eq!(edge_tuples(&graph_1t), edge_tuples(&graph_4t));
    assert_eq!(coverage_tuples(&graph_1t), coverage_tuples(&graph_4t));

    // 3. Verify multi-hop cross-file return/field/rebind calls resolved (non-vacuous).
    let consumer_calls = |catalog: &SymbolCatalog, graph: &CompactGraph| {
        let mut out: Vec<(String, String, String, usize)> = graph
            .edges
            .iter()
            .filter(|e| {
                matches!(e.kind.as_str(), "calls" | "possible_calls")
                    && e.path.ends_with("_consumer.py")
            })
            .map(|e| {
                let dst = catalog
                    .files
                    .values()
                    .flat_map(|f| &f.facts.nodes)
                    .find(|n| n.id == e.dst.as_ref())
                    .expect("dst node exists");
                let tail: Vec<_> = dst.qualname.rsplit('.').take(2).collect();
                let target = if tail.len() == 2 {
                    let owner_part = tail[1]
                        .strip_prefix("pkg_")
                        .and_then(|rest| rest.split_once('_'))
                        .map_or(tail[1], |(_, suffix)| suffix);
                    format!("{owner_part}.{}", tail[0])
                } else {
                    tail[0].to_owned()
                };
                (
                    e.kind.as_str().to_owned(),
                    e.evidence.as_str().to_owned(),
                    target,
                    e.line,
                )
            })
            .collect();
        out.sort();
        out
    };
    let calls_canonical = consumer_calls(&canonical, &graph_4t);
    let calls_reversed = consumer_calls(&reversed, &graph_rev_4t);
    assert!(
        calls_canonical
            .iter()
            .any(|(k, ev, dst, _)| k == "calls" && ev == "v2.save" && dst == "Store.save"),
        "expected multi-hop field+alias v2.save -> Store.save: {calls_canonical:#?}"
    );
    assert!(
        calls_canonical
            .iter()
            .any(|(k, ev, dst, _)| k == "calls" && ev == "r.save" && dst == "Store.save"),
        "expected 3-hop inferred return r.save -> Store.save: {calls_canonical:#?}"
    );
    assert!(
        calls_canonical
            .iter()
            .any(|(k, ev, dst, _)| k == "calls" && ev == "rebound.save" && dst == "Store.save")
            && calls_canonical
                .iter()
                .all(|(_, ev, dst, _)| !(ev == "rebound.save" && dst == "Alt.save")),
        "expected unconditional rebind rebound.save -> Store.save only: {calls_canonical:#?}"
    );
    assert!(
        calls_canonical
            .iter()
            .any(|(k, ev, dst, _)| k == "possible_calls"
                && ev == "consistent.save"
                && dst == "Store.save"),
        "expected conditional rebind consistent.save -> Store.save: {calls_canonical:#?}"
    );
    assert!(
        calls_canonical
            .iter()
            .any(|(k, ev, dst, _)| k == "possible_calls"
                && ev == "joined.save"
                && dst == "Store.save")
            && calls_canonical
                .iter()
                .any(|(k, ev, dst, _)| k == "possible_calls"
                    && ev == "joined.save"
                    && dst == "Alt.save"),
        "expected branch join joined.save -> Store.save & Alt.save: {calls_canonical:#?}"
    );

    // 4. Shuffled/reversed file order produces identical complete edge and coverage content.
    let normalize_tag = |s: &str, reverse: bool| -> String {
        if !reverse {
            return s.to_owned();
        }
        let (mut out, mut rest) = (String::with_capacity(s.len()), s);
        while let Some(pos) = rest.find("pkg_") {
            out.push_str(&rest[..pos]);
            let after = &rest[pos + 4..];
            if after.len() >= 4 && after.as_bytes()[3] == b'_' && after[..3].bytes().all(|b| b.is_ascii_digit()) {
                out.push_str(&format!("pkg_{:03}_", 999 - after[..3].parse::<usize>().unwrap()));
                rest = &after[4..];
            } else {
                out.push_str("pkg_");
                rest = after;
            }
        }
        out.push_str(rest);
        out
    };
    let normalized_edges = |catalog: &SymbolCatalog, graph: &CompactGraph, reverse: bool| {
        let qual: BTreeMap<&str, String> = catalog
            .files
            .values()
            .flat_map(|f| &f.facts.nodes)
            .map(|n| (n.id.as_str(), normalize_tag(&n.qualname, reverse)))
            .collect();
        let mut out: Vec<_> = graph
            .edges
            .iter()
            .map(|e| (qual[e.src.as_ref()].clone(), qual[e.dst.as_ref()].clone(), e.kind, normalize_tag(e.path.as_ref(), reverse), e.line, e.evidence.as_str().to_owned(), e.confidence, e.in_loop))
            .collect();
        out.sort();
        out
    };
    let normalized_coverage = |graph: &CompactGraph, reverse: bool| {
        let mut out: Vec<_> = graph
            .coverage
            .iter()
            .map(|c| (normalize_tag(c.path.as_ref(), reverse), c.line, c.span, c.expression.clone(), c.status.as_str().to_owned(), c.reason, normalize_tag(c.evidence.as_ref(), reverse), c.in_loop))
            .collect();
        out.sort();
        out
    };
    assert_eq!(calls_canonical, calls_reversed);
    assert_eq!(normalized_edges(&canonical, &graph_4t, false), normalized_edges(&reversed, &graph_rev_4t, true));
    assert_eq!(normalized_coverage(&graph_4t, false), normalized_coverage(&graph_rev_4t, true));

    // 5. Sealed 17-domain output_root parity on the >= 1024-owner corpus (1-thread == 4-thread).
    let workspace = crate::common::Workspace::new();
    workspace.write("src/pkg_000_store.py", "class Store:\n    def save(self):\n        pass\n");
    workspace.write("src/pkg_001_hop1.py", "from pkg_000_store import Store\ndef make_hop1():\n    return Store()\n");
    workspace.write("src/pkg_002_hop2.py", "from pkg_001_hop1 import make_hop1\ndef make_hop2():\n    return make_hop1()\n");
    for i in 0..260 {
        workspace.write(
            format!("src/pkg_{:03}_pad.py", 10 + i),
            &format!("from pkg_002_hop2 import make_hop2\ndef f0_{i}():\n    return make_hop2()\ndef f1_{i}():\n    f0_{i}().save()\ndef f2_{i}():\n    pass\n"),
        );
    }
    let [sealed_1t, sealed_4t] = [1, 4].map(|threads| {
        rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap().install(|| {
            acdd_code::pipeline::build(&workspace.path("src"), &workspace.path(format!("index-{threads}.sqlite")), None).unwrap()
        })
    });
    assert!(sealed_1t.nodes >= Some(1024), "expected >= 1024 sealed nodes");
    assert_eq!(sealed_1t.output_root, sealed_4t.output_root);
}
