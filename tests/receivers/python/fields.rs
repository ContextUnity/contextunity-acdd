use super::*;

#[test]
fn explicit_and_unique_init_fields_resolve_but_mutated_fields_do_not() {
    let source="class Client:\n    def execute(self): pass\nclass Wrapper:\n    declared: Client\n    def __init__(self, client: Client):\n        self.client = client\nclass Mutated:\n    def __init__(self, client: Client): self.client = client\n    def replace(self): self.client = unknown_factory()\ndef use(wrapper: Wrapper, mutated: Mutated):\n    wrapper.client.execute()\n    wrapper.declared.execute()\n    mutated.client.execute()\n";
    let facts = ast::extract("field_flow.py", "python", source).unwrap();
    let graph = linker::link(&BTreeMap::from([("field_flow.py".to_owned(), facts)]));
    for expression in ["wrapper.client.execute", "wrapper.declared.execute"] {
        assert_eq!(
            graph
                .coverage
                .iter()
                .find(|coverage| coverage.expression == expression)
                .unwrap()
                .status,
            "resolved",
            "{expression}"
        );
    }
    assert_eq!(
        graph
            .coverage
            .iter()
            .find(|coverage| coverage.expression == "mutated.client.execute")
            .unwrap()
            .status,
        "unresolved"
    );
    // Python descriptor receiver semantics: undecorated >=1 positional param binds first param
    // (even when named `me`); @classmethod binds first param; @staticmethod has no receiver.
    let rx_src = "class Bag:\n    def put(me, v):\n        me.item = v\n        return me.item\n    @classmethod\n    def make(klass, v):\n        return klass(v)\n    @staticmethod\n    def helper(v):\n        return v\n    def kw_only(*, value):\n        return value.x\n    @classmethod\n    def cls_kw_only(*, value):\n        return value.x\n    def comment_kw(\n        # trivia\n        *, value):\n        return value.x\n    def comment_splat(\n        # trivia\n        *args, value):\n        return value\n    def comment_kwargs(\n        # trivia\n        **kwargs):\n        return kwargs\n    def pos_then_kw(me, *, value):\n        return me.item\n    def pos_only(me, /, value):\n        return me.item\n";
    let rx_facts = ast::extract("bag.py", "python", rx_src).unwrap();
    let detail = |name: &str, key: &str| {
        rx_facts
            .nodes
            .iter()
            .find(|n| n.name == name)
            .unwrap()
            .detail_entry(key)
            .clone()
    };
    use acdd_index::models::details::NodeDetailKey;
    for (name, receiver, is_static, params) in [
        ("put", Some("me"), false, serde_json::json!(["v"])),
        ("make", Some("klass"), false, serde_json::json!(["v"])),
        ("helper", None, true, serde_json::json!(["v"])),
        ("kw_only", None, true, serde_json::json!(["value"])),
        ("cls_kw_only", None, true, serde_json::json!(["value"])),
        ("comment_kw", None, true, serde_json::json!(["value"])),
        (
            "comment_splat",
            None,
            true,
            serde_json::json!(["args", "value"]),
        ),
        ("comment_kwargs", None, true, serde_json::json!(["kwargs"])),
        (
            "pos_then_kw",
            Some("me"),
            false,
            serde_json::json!(["value"]),
        ),
        ("pos_only", Some("me"), false, serde_json::json!(["value"])),
    ] {
        match receiver {
            Some(expected) => assert_eq!(
                detail(name, NodeDetailKey::RECEIVER_NAME),
                expected,
                "{name}"
            ),
            None => assert!(
                detail(name, NodeDetailKey::RECEIVER_NAME).is_null(),
                "{name}"
            ),
        }
        assert_eq!(
            detail(name, NodeDetailKey::IS_STATIC) == true,
            is_static,
            "{name}"
        );
        assert_eq!(detail(name, NodeDetailKey::PARAMS), params, "{name}");
    }
    assert!(
        rx_facts.nodes.iter().any(|n| n.name == "item"),
        "implicit field from me.item = v missing: {:?}",
        rx_facts.nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
    );
    assert!(
        rx_facts
            .references
            .iter()
            .any(|r| r.expression == "me.item" && r.kind == "references"),
        "member_access read me.item missing: {:?}",
        rx_facts.references
    );
}

#[test]
fn chained_value_flow_and_bound_method_matrix() {
    struct Case {
        name: &'static str,
        files: &'static [(&'static str, &'static str)],
        path: &'static str,
        expected: &'static [(&'static str, &'static str)],
    }

    let cases = [
        Case {
            name: "chained_self_fields",
            files: &[(
                "chain.py",
                "class Leaf:\n\
                 \x20   def execute(self) -> 'Done': return Done()\n\
                 class Done:\n\
                 \x20   def finish(self): pass\n\
                 class Mid:\n\
                 \x20   def __init__(self, leaf: Leaf):\n\
                 \x20       self.leaf = leaf\n\
                 class Root:\n\
                 \x20   def __init__(self, mid: Mid):\n\
                 \x20       self.mid = mid\n\
                 \x20   def run(self):\n\
                 \x20       self.mid.leaf.execute()\n\
                 \x20       res = self.mid.leaf.execute()\n\
                 \x20       res.finish()\n\
                 \x20       fn = self.mid.leaf.execute\n\
                 \x20       fn()\n\
                 class BadRoot:\n\
                 \x20   def __init__(self, mid):\n\
                 \x20       self.mid = mid\n\
                 \x20   def run(self):\n\
                 \x20       self.mid.leaf.execute()\n",
            )],
            path: "chain.py",
            expected: &[
                ("self.mid.leaf.execute", "resolved"),
                ("self.mid.leaf.execute", "resolved"),
                ("res.finish", "resolved"),
                ("self.mid.leaf.execute", "unresolved"),
                ("fn", "resolved"),
                ("self.mid.leaf.execute", "unresolved"),
            ],
        },
        Case {
            name: "return_type_call_chains",
            files: &[(
                "ret_chain.py",
                "class Done:\n\
                 \x20   def finish(self): pass\n\
                 class Mid:\n\
                 \x20   def step(self) -> Done: return Done()\n\
                 def start() -> Mid: return Mid()\n\
                 def unknown_start(): return object()\n\
                 def run():\n\
                 \x20   start().step().finish()\n\
                 \x20   unknown_start().step().finish()\n",
            )],
            path: "ret_chain.py",
            expected: &[
                ("start().step().finish", "resolved"),
                ("unknown_start().step().finish", "unresolved"),
            ],
        },
        Case {
            name: "module_bound_method_variables",
            files: &[(
                "bound.py",
                "class Config:\n\
                 \x20   def load(self): pass\n\
                 class Registry:\n\
                 \x20   def get(self, key: str) -> Config: return Config()\n\
                 _registry = Registry()\n\
                 get_core_config = _registry.get\n\
                 rebound_fn = _registry.get\n\
                 rebound_fn = unknown_fn\n\
                 def use():\n\
                 \x20   cfg = get_core_config('a')\n\
                 \x20   cfg.load()\n\
                 \x20   bad = rebound_fn('b')\n\
                 \x20   bad.load()\n",
            )],
            path: "bound.py",
            expected: &[
                ("get_core_config", "resolved"),
                ("cfg.load", "resolved"),
                ("bad.load", "unresolved"),
            ],
        },
        Case {
            name: "module_type_alias",
            files: &[
                (
                    "mod_types.py",
                    "class Client:\n\
                     \x20   def execute(self): pass\n",
                ),
                (
                    "alias_user.py",
                    "import mod_types\n\
                     Alias = mod_types.Client\n\
                     MissingAlias = mod_types.NoSuchType\n\
                     def make():\n\
                     \x20   obj = Alias()\n\
                     \x20   obj.execute()\n\
                     \x20   bad = MissingAlias()\n\
                     \x20   bad.execute()\n\
                     def accept(c: Alias):\n\
                     \x20   c.execute()\n",
                ),
            ],
            path: "alias_user.py",
            expected: &[
                ("obj.execute", "resolved"),
                ("bad.execute", "unresolved"),
                ("c.execute", "resolved"),
            ],
        },
        Case {
            name: "implicit_splat_params",
            files: &[(
                "splat.py",
                "def accept(*args, **kwargs):\n\
                 \x20   kwargs.get('k')\n\
                 \x20   args.count(1)\n\
                 \x20   kwargs.nonexistent_method()\n\
                 def overwritten(*args, **kwargs):\n\
                 \x20   kwargs = unknown_val()\n\
                 \x20   kwargs.get('k')\n",
            )],
            path: "splat.py",
            expected: &[
                ("kwargs.get", "external"),
                ("args.count", "external"),
                ("kwargs.nonexistent_method", "unresolved"),
                ("kwargs.get", "unresolved"),
            ],
        },
        Case {
            name: "classmethod_cls_and_self_guard",
            files: &[(
                "cls_ctor.py",
                "class Item:\n\
                 \x20   def process(self): pass\n\
                 \x20   @classmethod\n\
                 \x20   def create(cls):\n\
                 \x20       inst = cls()\n\
                 \x20       return inst\n\
                 \x20   def bad_self_call(self):\n\
                 \x20       inst = self()\n\
                 \x20       inst.process()\n\
                 \x20   @staticmethod\n\
                 \x20   def not_cm(cls):\n\
                 \x20       inst = cls()\n\
                 \x20       inst.process()\n\
                 def use():\n\
                 \x20   Item.create().process()\n",
            )],
            path: "cls_ctor.py",
            expected: &[
                ("inst.process", "unresolved"),
                ("inst.process", "unresolved"),
                ("Item.create().process", "resolved"),
            ],
        },
        Case {
            name: "super_method_and_shadow",
            files: &[(
                "super_flow.py",
                "class Done:\n\
                 \x20   def finish(self): pass\n\
                 class Base:\n\
                 \x20   def build(self) -> Done: return Done()\n\
                 class Child(Base):\n\
                 \x20   def build(self):\n\
                 \x20       res = super().build()\n\
                 \x20       res.finish()\n\
                 \x20       return res\n\
                 class Shadowed(Base):\n\
                 \x20   def build(self):\n\
                 \x20       super = unknown_super\n\
                 \x20       super().build()\n",
            )],
            path: "super_flow.py",
            expected: &[
                ("super().build", "resolved"),
                ("res.finish", "resolved"),
                ("super().build", "unresolved"),
            ],
        },
    ];

    for case in &cases {
        let mut facts = BTreeMap::new();
        for (path, source) in case.files {
            facts.insert(
                (*path).to_owned(),
                ast::extract(path, "python", source).unwrap(),
            );
        }
        let graph = linker::link(&facts);
        let mut seen_by_expr: BTreeMap<&str, usize> = BTreeMap::new();
        for (expr, want) in case.expected {
            let idx = *seen_by_expr.get(expr).unwrap_or(&0);
            seen_by_expr.insert(expr, idx + 1);
            let matches: Vec<_> = graph
                .coverage
                .iter()
                .filter(|c| c.path == case.path && c.expression == *expr)
                .collect();
            let got = matches.get(idx).map(|c| outcome(c));
            assert_eq!(
                got,
                Some(*want),
                "case={} expr={expr} occurrence={idx} all={matches:?}",
                case.name
            );
        }
    }
}
