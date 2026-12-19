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
