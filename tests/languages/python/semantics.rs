use super::*;

type CoverageExpectation<'a> = (&'a str, usize, &'a str, &'a str, &'a str, usize);
type EdgeExpectation<'a> = (&'a str, &'a str, &'a str, usize);
type LinkCase<'a> = (
    &'a str,
    &'a [(&'a str, &'a str)],
    &'a [CoverageExpectation<'a>],
    &'a [EdgeExpectation<'a>],
);

fn python_extracted(path: &str, source: &str) -> acdd_index::models::Facts {
    ExtractorHarness::for_lang("python")
        .at_path(path)
        .extract(source)
}

#[test]
fn python_scope_metadata() {
    for (case_id,
 path,
 source,
 expectations) in [
        ("typed_parameters_preserve_forward_qualified_and_default_types_in_their_scope",
 "parameters.py",
"class Service:\n    def execute(self): pass\ndef run(service: Service, forward: 'pkg.Service', default: pkg.Service = None, *items: Service, **options: 'pkg.Service'):\n    def nested(service: Other): pass\n    return service.execute()\nclass Client:\n    def call(self, service: Service): return service.execute()\ndef untyped(service): return service.execute()\n",
 vec![
            ("run",
 "param_types",
 Some(json!({"service":"Service",
 "forward":"pkg.Service",
 "default":"pkg.Service"}))),

            ("nested",
 "param_types",
 Some(json!({"service":"Other"}))),

            ("call",
 "param_types",
 Some(json!({"service":"Service"}))),

            ("untyped",
 "param_types",
 None),

        ]),

        ("class_assignments_are_bindings_without_leaking_nested_callable_assignments",
 "class_bindings.py",
 "class Model:\n    objects = factory()\n    execute: object = custom\n    def method(self):\n        local = 1\n    class Nested:\n        nested = 1\n",
 vec![("Model",
 "bindings",
 Some(json!(["execute",
 "objects"])))]),

    ] {
        let facts = python_extracted(path,
 source);
        assert!(facts.errors.is_empty(),
 "{case_id}: {:?}",
 facts.errors);
        for (name,
 field,
 expected) in expectations {
            let node = facts.nodes.iter().find(|n| n.name == name).unwrap();
            let details = crate::common::assertions::projected_node_details(&facts,
 node);
            let actual = details.get(field).map(|value| match (field, value.as_object()) {
                ("param_types", Some(types)) => json!(types
                    .iter()
                    .map(|(name, annotation)| (name.clone(), annotation["text"].clone()))
                    .collect::<serde_json::Map<_, _>>()),
                _ => value.clone(),
            });
            assert_eq!(actual.as_ref(), expected.as_ref(), "{case_id}: {name}.{field}");
        }
    }
}

#[test]
fn computed_receiver_hints_are_structural_and_preserve_original_expression() {
    use acdd_index::semantic::types::{model::ValueExpr, primitives::SourcePosition};
    let source = "def run():\n    'value'.upper()\n    r'value'.strip()\n    b'value'.upper()\n    f'{value}'.upper()\n    Widget().execute()\n    package.Widget().execute()\n    super().execute()\n    super(Widget, self).execute()\n    response.request().consume()\n    factory().request().consume()\n";
    let facts = python_extracted("computed.py", source);
    assert!(facts.errors.is_empty(), "{:?}", facts.errors);
    let hint = |expression| {
        &facts
            .references
            .iter()
            .find(|reference| reference.expression == expression)
            .unwrap()
            .receiver_hint
    };
    assert!(
        matches!(hint("'value'.upper"), Some(ReceiverHint::StringLiteral { member }) if member == "upper")
    );
    assert!(
        matches!(hint("r'value'.strip"), Some(ReceiverHint::StringLiteral { member }) if member == "strip")
    );
    assert!(hint("b'value'.upper").is_none());
    assert!(hint("f'{value}'.upper").is_none());
    assert!(
        matches!(hint("Widget().execute"), Some(ReceiverHint::TypedCallResult { value: ValueExpr::Call { callee, site: None }, member }) if callee == "Widget" && member == "execute")
    );
    assert!(
        matches!(hint("package.Widget().execute"), Some(ReceiverHint::TypedCallResult { value: ValueExpr::Call { callee, site: None }, member }) if callee == "package.Widget" && member == "execute")
    );
    assert!(
        matches!(hint("super().execute"), Some(ReceiverHint::Super { member }) if member == "execute")
    );
    assert!(hint("super(Widget, self).execute").is_none());
    assert!(
        matches!(hint("response.request().consume"), Some(ReceiverHint::TypedCallResult { value: ValueExpr::Call { callee, site: None }, member }) if callee == "response.request" && member == "consume")
    );
    let Some(ReceiverHint::TypedCallResult {
        value: ValueExpr::Call {
            callee,
            site: Some(site),
        },
        member,
    }) = hint("factory().request().consume")
    else {
        panic!("nested receiver must retain its canonical call evidence");
    };
    assert_eq!(callee, "request");
    assert_eq!(member, "consume");
    assert_eq!(
        site.position,
        SourcePosition {
            line: 11,
            column: 4
        }
    );
    assert!(site.arguments.is_empty());
    assert!(
        matches!(site.receiver.as_deref(), Some(ValueExpr::Call { callee, site: None }) if callee == "factory")
    );
}

#[test]
fn python_local_receiver_identity() {
    let cases: &[LinkCase<'_>] = &[
        ("verified_constructor_super_and_known_string_methods_resolve_at_the_linker",
            &[("resolved.py",
            "class Base:\n    def execute(self): pass\nclass Child(Base):\n    def execute(self): pass\n    def run(self): return super().execute()\ndef direct(): return Base().execute()\ndef literal(): return 'value'.upper()\ndef invalid(): return 'value'.invented_method()\n")],
            &[("resolved.py",
                    0,
                    "super().execute",
                    "resolved",
                    "",
                    1),
                ("resolved.py",
                    0,
                    "Base().execute",
                    "resolved",
                    "",
                    1),
                ("resolved.py",
                    0,
                    "'value'.upper",
                    "resolved",
                    "",
                    1),
                ("resolved.py",
                    0,
                    "'value'.invented_method",
                    "unresolved",
                    "",
                    1)],
            &[("",
                    "resolved.Base.execute",
                    "",
                    2)]),

        ("local_receiver_dictionary_and_logger_methods_resolve_in_function_scope",
            &[("decode.py",
            "\nfrom typing import Mapping\nimport logging\n\ndef decode(raw: Mapping[str, object], logger: logging.LoggerAdapter):\n    val = raw.get(\"field\")\n    items = raw.items()\n    keys = raw.keys()\n    values = raw.values()\n    logger.info(\"decoded\")\n    logger.warning(\"retry\")\n    logger.debug(\"details\")\n    logger.error(\"failed\")\n\ndef helper():\n    row = {\"id\": 1}\n    row.get(\"id\")\n    row.keys()\n    row.values()\n    row.update({\"next\": 2})\n    return row.pop(\"id\")\n\nclass LocalMapping:\n    def get(self, key): return key\n\ndef local(mapping: LocalMapping):\n    return mapping.get(\"field\")\n\ndef conventional(logger, log):\n    logger.exception(\"failed\")\n    log.debug(\"details\")\n")],
            &[("decode.py",
                    0,
                    "mapping.get",
                    "resolved",
                    "",
                    1),
                ("decode.py",
                    0,
                    "raw.get",
                    "external",
                    "Python standard library",
                    1),
                ("decode.py",
                    0,
                    "raw.items",
                    "external",
                    "Python standard library",
                    1),
                ("decode.py",
                    0,
                    "raw.keys",
                    "external",
                    "Python standard library",
                    1),
                ("decode.py",
                    0,
                    "raw.values",
                    "external",
                    "Python standard library",
                    1),
                ("decode.py",
                    0,
                    "row.get",
                    "external",
                    "Python standard library",
                    1),
                ("decode.py",
                    0,
                    "row.keys",
                    "external",
                    "Python standard library",
                    1),
                ("decode.py",
                    0,
                    "row.values",
                    "external",
                    "Python standard library",
                    1),
                ("decode.py",
                    0,
                    "row.update",
                    "external",
                    "Python standard library",
                    1),
                ("decode.py",
                    0,
                    "row.pop",
                    "external",
                    "Python standard library",
                    1),
                ("decode.py",
                    0,
                    "logger.info",
                    "external",
                    "logging.LoggerAdapter",
                    1),
                ("decode.py",
                    0,
                    "logger.warning",
                    "external",
                    "logging.LoggerAdapter",
                    1),
                ("decode.py",
                    0,
                    "logger.debug",
                    "external",
                    "logging.LoggerAdapter",
                    1),
                ("decode.py",
                    0,
                    "logger.error",
                    "external",
                    "logging.LoggerAdapter",
                    1),
                ("decode.py",
                    0,
                    "logger.exception",
                    "unresolved",
                    "",
                    1),
                ("decode.py",
                    0,
                    "log.debug",
                    "unresolved",
                    "",
                    1)],
            &[("",
                    "decode.LocalMapping.get",
                    "mapping.get",
                    1)]),

        ("inherited_self_member_resolves_cross_file_mixin_methods",
            &[("pkg/__init__.py",
                ""),
                ("pkg/connection.py",
                "class SqliteConnectionMixin:\n    def _get_connection(self):\n        return self\n"),
                ("pkg/projection.py",
                "from .connection import SqliteConnectionMixin\nclass SqliteCellEdgeProjectionLayer(SqliteConnectionMixin):\n    pass\n"),
                ("pkg/validation.py",
                "from .projection import SqliteCellEdgeProjectionLayer\nclass SqliteCellEdgeValidationLayer(SqliteCellEdgeProjectionLayer):\n    pass\n"),
                ("pkg/mutations.py",
            "from .validation import SqliteCellEdgeValidationLayer\nclass SqliteCellEdgeMutationLayer(SqliteCellEdgeValidationLayer, UnindexedBase):\n    def execute(self):\n        self._get_connection()\n        self._missing_method()\n")],
            &[("pkg/mutations.py",
                    4,
                    "self._get_connection",
                    "resolved",
                    "",
                    1),
                ("pkg/mutations.py",
                    5,
                    "self._missing_method",
                    "unresolved",
                    "",
                    1)],
            &[]),

        ("nested_self_and_unbound_cls_do_not_take_the_enclosing_class",
            &[("src/repo.py",
            "import sqlite3\n\nclass Repo:\n    def connect(cls) -> sqlite3.Connection:\n        return sqlite3.connect(':memory:')\n\n    def save(self) -> sqlite3.Connection:\n        return sqlite3.connect(':memory:')\n\n    def run(self):\n        def helper(self):\n            nested = self.save()\n            nested.execute('SELECT 1')\n        borrowed = cls.connect()\n        borrowed.execute('SELECT 2')\n\n    def make(cls):\n        owned = cls.connect()\n        owned.execute('SELECT 3')\n")],
            &[("src/repo.py",
                    0,
                    "nested.execute",
                    "unresolved",
                    "",
                    1),
                ("src/repo.py",
                    0,
                    "borrowed.execute",
                    "unresolved",
                    "",
                    1),
                ("src/repo.py",
                    0,
                    "owned.execute",
                    "external",
                    "sqlite3.Connection",
                    1)],
            &[]),

        ("global_name_declaration_does_not_mask_same_named_instance_field",
            &[("fields.py",
                "class Client:\n    def run(self):\n        pass\n\nclass Box:\n    def __init__(self):\n        global client\n        self.client = Client()\n\ndef invoke(box: Box):\n    box.client.run()\n"),
                ("nonlocal_fields.py",
            "class LocalClient:\n    def run(self):\n        pass\n\ndef outer():\n    client = None\n    class Box:\n        def __init__(self):\n            nonlocal client\n            self.client = LocalClient()\n        def invoke(self):\n            self.client.run()\n")],
            &[("fields.py",
                    11,
                    "box.client.run",
                    "resolved",
                    "",
                    1),
                ("nonlocal_fields.py",
                    12,
                    "self.client.run",
                    "resolved",
                    "",
                    1)],
            &[("fields.invoke",
                    "fields.Client.run",
                    "",
                    1)])
    ];
    assert_link_cases(cases);
}

#[test]
fn logging_factory_methods_have_verified_builtin_origin_after_persistence() {
    let w = fixture_workspace(&[]);
    let source = "import logging\nlogging.basicConfig(level=logging.INFO)\nlogger = logging.getLogger(__name__)\nlogger.info('i')\nlogger.warning('w')\nlogger.error('e')\nlogger.debug('d')\nlogger.exception('x')\nlogger.process('x')\ndef unknown(logger):\n    logger.info('x')\n";
    let service_source = "import sqlite3\nimport logging\n\ndef run(conn: sqlite3.Connection, adapter: logging.LoggerAdapter):\n    conn.execute('SELECT 1')\n    conn.commit()\n    conn.rollback()\n    conn.cursor()\n    conn.close()\n    conn.unknown_method()\n    adapter.info('i')\n    adapter.warning('w')\n    adapter.error('e')\n    adapter.debug('d')\n    adapter.critical('c')\n    adapter.exception('x')\n    adapter.unknown_call()\n";
    w.write("src/factory.py", source);
    w.write(
        "src/rebound.py",
        "import logging\nlogging = object()\nlogger = logging.getLogger(__name__)\nlogger.info('x')\n",
    );
    w.write("src/service.py", service_source);
    let check = |conn: &rusqlite::Connection| {
        for (line, method) in [
            (4, "info"),
            (5, "warning"),
            (6, "error"),
            (7, "debug"),
            (8, "exception"),
        ] {
            let expression = format!("logger.{method}");
            let (status, evidence) = persisted_coverage(conn, "src/factory.py", line, &expression);
            assert_eq!(status, "external", "{expression}: {evidence}");
            assert_eq!(evidence, "builtin:logging.Logger");
        }
        assert_eq!(
            persisted_status(conn, "src/factory.py", 9, "logger.process"),
            "unresolved"
        );
        assert_eq!(
            persisted_status(conn, "src/factory.py", 11, "logger.info"),
            "unresolved"
        );
        assert_eq!(
            persisted_status(conn, "src/rebound.py", 4, "logger.info"),
            "unresolved"
        );

        let (status, evidence) = persisted_coverage(conn, "src/service.py", 1, "sqlite3");
        assert_eq!(status, "external");
        assert_eq!(evidence, "sqlite3");

        let (status, evidence) =
            persisted_coverage(conn, "src/service.py", 4, "sqlite3.Connection");
        assert_eq!(status, "external");
        assert!(evidence.contains("sqlite3"), "{evidence}");

        for (line, method) in [
            (5, "execute"),
            (6, "commit"),
            (7, "rollback"),
            (8, "cursor"),
            (9, "close"),
        ] {
            let expression = format!("conn.{method}");
            let (status, evidence) = persisted_coverage(conn, "src/service.py", line, &expression);
            assert_eq!(status, "external", "{expression}: {evidence}");
            assert!(
                evidence.contains("sqlite3.Connection"),
                "{expression}: {evidence}"
            );
        }
        assert_eq!(
            persisted_status(conn, "src/service.py", 10, "conn.unknown_method"),
            "unresolved"
        );

        for (line, method) in [
            (11, "info"),
            (12, "warning"),
            (13, "error"),
            (14, "debug"),
            (15, "critical"),
            (16, "exception"),
        ] {
            let expression = format!("adapter.{method}");
            let (status, evidence) = persisted_coverage(conn, "src/service.py", line, &expression);
            assert_eq!(status, "external", "{expression}: {evidence}");
            assert!(
                evidence == "logging.LoggerAdapter",
                "{expression}: {evidence}"
            );
        }
        assert_eq!(
            persisted_status(conn, "src/service.py", 17, "adapter.unknown_call"),
            "unresolved"
        );

        let contains_edges: i64 = query_scalar(
            conn,
            "SELECT count(*) FROM edge_occurrences o JOIN path_dictionary p ON p.path_id=o.owner_id WHERE p.path='src/service.py' AND o.kind='contains'",
            [],
        );
        assert_eq!(contains_edges, 2);

        let calls_edges: i64 = query_scalar(
            conn,
            "SELECT count(*) FROM edge_occurrences o JOIN path_dictionary p ON p.path_id=o.owner_id WHERE p.path='src/service.py' AND o.kind='calls'",
            [],
        );
        assert_eq!(
            calls_edges, 0,
            "no fabricated calls edges should be emitted for unknown calls"
        );
    };
    w.build();
    let cold = w.open();
    check(&cold);
    drop(cold);
    w.write("src/factory.py", &format!("{source}# index delta\n"));
    w.write(
        "src/service.py",
        &format!("{service_source}# index delta\n"),
    );
    w.delta(&["src/factory.py", "src/service.py"]);
    let delta = w.open();
    check(&delta);
}

#[test]
fn python_context_value_returns() {
    let cases: &[LinkCase<'_>] = &[
        ("with_statement_as_target_uses_the_context_value",
            &[("ctx.py",
            "class Conn:\n    def execute(self):\n        return 1\n\ndef use():\n    with Conn() as db:\n        db.execute()\n    db.execute()\n")],
            &[("ctx.py",
                    0,
                    "db.execute",
                    "resolved",
                    "",
                    2)],
            &[("",
                    "ctx.Conn.execute",
                    "db.execute",
                    2)]),

        ("call_return_type_and_context_manager_propagation_resolves_receiver_types",
            &[("db_factory.py",
                "import sqlite3\n\ndef get_db() -> sqlite3.Connection:\n    return sqlite3.connect(':memory:')\n\ndef unannotated_db():\n    return sqlite3.connect(':memory:')\n"),
                ("consumer.py",
                "import sqlite3\nfrom db_factory import get_db, unannotated_db\n\ndef run():\n    with get_db() as db:\n        db.execute('SELECT 1')\n    with unannotated_db() as raw:\n        raw.execute('SELECT 2')\n    conn = get_db()\n    conn.execute('SELECT 3')\n"),
                ("mixin_consumer.py",
            "import sqlite3\nclass BaseRepo:\n    def get_conn(self) -> sqlite3.Connection:\n        return sqlite3.connect(':memory:')\n\nclass ChildRepo(BaseRepo):\n    def perform(self):\n        with self.get_conn() as db:\n            db.execute('SELECT 4')\n")],
            &[("consumer.py",
                    8,
                    "raw.execute",
                    "unresolved",
                    "",
                    1),
                ("consumer.py",
                    6,
                    "db.execute",
                    "external",
                    "sqlite3.Connection",
                    1),
                ("consumer.py",
                    10,
                    "conn.execute",
                    "external",
                    "sqlite3.Connection",
                    1),
                ("mixin_consumer.py",
                    9,
                    "db.execute",
                    "external",
                    "sqlite3.Connection",
                    1)],
            &[])
    ];
    assert_link_cases(cases);
}

#[test]
fn python_iterable_and_async_return_authority() {
    let cases: &[LinkCase<'_>] = &[
        ("loop_element_types_require_proven_unshadowed_iterables::resolved_source",
            &[("loop_service.py",
            "from typing import Sequence, Mapping, Iterable\n\ndef process_list(items: list[dict]):\n    for row in items:\n        row.get('key')\n\ndef process_seq(items: Sequence[Mapping]):\n    for row in items:\n        row.get('key')\n\ndef process_iter(items: Iterable[dict]):\n    for row in items:\n        row.get('key')\n\ndef process_untyped(items):\n    for row in items:\n        row.get('key')\n")],
            &[("loop_service.py",
                    5,
                    "row.get",
                    "external",
                    "Python standard library",
                    1),
                ("loop_service.py",
                    9,
                    "row.get",
                    "external",
                    "Python standard library",
                    1),
                ("loop_service.py",
                    13,
                    "row.get",
                    "external",
                    "Python standard library",
                    1),
                ("loop_service.py",
                    17,
                    "row.get",
                    "unresolved",
                    "",
                    1)],
            &[]),

        ("loop_element_types_require_proven_unshadowed_iterables::guarded_source",
            &[("loop_guard.py",
            "class Sequence:\n    pass\n\ndef rebound(items: list[dict]):\n    items = None\n    for row in items:\n        row.get('key')\n\ndef shadowed(items: Sequence[dict]):\n    for row in items:\n        row.get('key')\n")],
            &[("loop_guard.py",
                    7,
                    "row.get",
                    "unresolved",
                    "",
                    1),
                ("loop_guard.py",
                    11,
                    "row.get",
                    "unresolved",
                    "",
                    1)],
            &[]),

        ("awaited_generic_returns_provide_only_proven_loop_element_types",
            &[("providers.py",
                "def passthrough(fn):\n    return fn\n\nasync def typed_rows() -> list[dict[str, object]]:\n    return []\n\nasync def untyped_rows():\n    return []\n\n@passthrough\nasync def decorated_rows() -> list[dict[str, object]]:\n    return []\n"),
                ("consumer.py",
            "from providers import typed_rows, untyped_rows, decorated_rows\n\nasync def run():\n    typed_items = await typed_rows()\n    for item in typed_items:\n        item.get('typed')\n    untyped_items = await untyped_rows()\n    for unknown in untyped_items:\n        unknown.get('unknown')\n    decorated_items = await decorated_rows()\n    for decorated in decorated_items:\n        decorated.get('decorated')\n")],
            &[("consumer.py",
                    6,
                    "item.get",
                    "external",
                    "Python standard library",
                    1),
                ("consumer.py",
                    9,
                    "unknown.get",
                    "unresolved",
                    "",
                    1),
                ("consumer.py",
                    12,
                    "decorated.get",
                    "unresolved",
                    "",
                    1)],
            &[]),

        ("awaited_typed_receiver_methods_preserve_async_return_types",
            &[("models.py",
                "class Worker:\n    def work(self) -> None:\n        pass\n\nclass Client:\n    async def fetch(self) -> Worker:\n        return Worker()\n\n    async def fetch_all(self) -> list[Worker]:\n        return []\n"),
                ("consumer.py",
            "from models import Client\n\nasync def typed(client: Client):\n    result = await client.fetch()\n    result.work()\n\nasync def untyped(client):\n    result = await client.fetch()\n    result.work()\n\nasync def shadowed(client: Client):\n    client = object()\n    result = await client.fetch()\n    result.work()\n\nasync def spaced(client: Client):\n    result = await client . fetch()\n    result.work()\n\nasync def typed_collection(client: Client):\n    results = await client.fetch_all()\n    for worker in results:\n        worker.work()\n")],
            &[("consumer.py",
                    5,
                    "result.work",
                    "resolved",
                    "",
                    1),
                ("consumer.py",
                    18,
                    "result.work",
                    "resolved",
                    "",
                    1),
                ("consumer.py",
                    23,
                    "worker.work",
                    "resolved",
                    "",
                    1),
                ("consumer.py",
                    9,
                    "result.work",
                    "unresolved",
                    "",
                    1),
                ("consumer.py",
                    14,
                    "result.work",
                    "unresolved",
                    "",
                    1)],
            &[("consumer.typed",
                    "models.Worker.work",
                    "",
                    1),
                ("consumer.spaced",
                    "models.Worker.work",
                    "",
                    1),
                ("consumer.typed_collection",
                    "models.Worker.work",
                    "",
                    1)])
    ];
    assert_link_cases(cases);
}

fn assert_link_cases(cases: &[LinkCase<'_>]) {
    for &(case_id, files, expectations, edge_expectations) in cases {
        let catalog = ExtractorHarness::linked_with_root("python", files, None);
        for facts in catalog.facts.values() {
            assert!(facts.errors.is_empty(), "{case_id}: {:?}", facts.errors);
        }
        for &(path, line, expression, status, evidence, count) in expectations {
            let rows: Vec<_> = catalog
                .graph
                .coverage
                .iter()
                .filter(|c| {
                    c.path == path && (line == 0 || c.line == line) && c.expression == expression
                })
                .collect();
            assert_eq!(rows.len(), count, "{case_id}: {path}:{line} {expression}");
            for actual in rows {
                let observed = if line == 0 {
                    crate::support::outcome(&actual.status, &actual.evidence)
                } else {
                    catalog.coverage_line(path, line, expression)
                };
                assert_eq!(observed, status, "{case_id}: {actual:#?}");
                assert!(actual.evidence.contains(evidence), "{case_id}: {actual:#?}");
            }
        }
        for &(source, target, expression, count) in edge_expectations {
            let target_id = &catalog
                .facts
                .values()
                .flat_map(|f| &f.nodes)
                .find(|n| n.qualname == target)
                .unwrap()
                .id;
            let actual = if source.is_empty() {
                catalog
                    .graph
                    .edges
                    .iter()
                    .filter(|edge| {
                        edge.kind == "calls"
                            && &edge.dst == target_id
                            && (expression.is_empty() || edge.evidence == expression)
                    })
                    .count()
            } else {
                catalog
                    .edge_qualnames(source, "calls")
                    .iter()
                    .filter(|name| name.as_str() == target)
                    .count()
            };
            assert_eq!(
                actual, count,
                "{case_id}: {source} -> {target} ({expression})"
            );
        }
    }
}

#[test]
fn python_typing_chains_context_and_super_matrix() {
    let cases: &[LinkCase<'_>] = &[
        (
            "callable_protocol_and_type_subscripts",
            &[(
                "app.py",
                concat!(
                    "from typing import Callable, Generic, Protocol, Type, TypeVar\n",
                    "T = TypeVar('T')\n",
                    "class Client:\n",
                    "    def __init__(self): pass\n",
                    "    def execute(self): pass\n",
                    "    @classmethod\n",
                    "    def from_env(cls): pass\n",
                    "class Box:\n",
                    "    def fetch(self): pass\n",
                    "type AliasBox = Box[Client]\n",
                    "class Repo(Generic[T]):\n",
                    "    def fetch(self): pass\n",
                    "class Runner(Protocol):\n",
                    "    def __call__(self, x: int) -> Client: ...\n",
                    "def run(cb: Callable[[int], Client], cb_none: Callable[[int], None], runner: Runner, cls: type[Client], tcls: Type[Client], repo: Repo[Client], box: AliasBox):\n",
                    "    c1 = cb(1)\n",
                    "    c1.execute()\n",
                    "    cb(1).execute()\n",
                    "    cb_none(1)\n",
                    "    cb_none(1).anything()\n",
                    "    c2 = runner(1)\n",
                    "    c2.execute()\n",
                    "    runner(1).execute()\n",
                    "    inst = cls()\n",
                    "    inst.execute()\n",
                    "    cls().execute()\n",
                    "    cls.from_env()\n",
                    "    tcls().execute()\n",
                    "    repo.fetch()\n",
                    "    box.fetch()\n",
                ),
            )],
            &[
                ("app.py", 16, "cb", "resolved", "", 1),
                ("app.py", 17, "c1.execute", "resolved", "", 1),
                ("app.py", 18, "cb(1).execute", "resolved", "", 1),
                ("app.py", 19, "cb_none", "resolved", "", 1),
                ("app.py", 20, "cb_none(1).anything", "unresolved", "", 1),
                ("app.py", 21, "runner", "resolved", "", 1),
                ("app.py", 22, "c2.execute", "resolved", "", 1),
                ("app.py", 23, "runner(1).execute", "resolved", "", 1),
                ("app.py", 24, "cls", "resolved", "", 1),
                ("app.py", 25, "inst.execute", "resolved", "", 1),
                ("app.py", 26, "cls().execute", "resolved", "", 1),
                ("app.py", 27, "cls.from_env", "resolved", "", 1),
                ("app.py", 28, "tcls().execute", "resolved", "", 1),
                ("app.py", 29, "repo.fetch", "resolved", "", 1),
                ("app.py", 30, "box.fetch", "unresolved", "", 1),
            ],
            &[
                ("", "app.Client.execute", "", 7),
                ("", "app.Runner.__call__", "", 2),
                ("", "app.Repo.fetch", "", 1),
            ],
        ),
        (
            "bytearray_pathlib_fstring_slice_context_super_and_chains",
            &[(
                "ops.py",
                concat!(
                    "from pathlib import Path\n",
                    "class Session:\n",
                    "    def query(self): pass\n",
                    "class Pool:\n",
                    "    def __enter__(self) -> Session:\n",
                    "        return Session()\n",
                    "class AsyncPool:\n",
                    "    async def __aenter__(self) -> Session:\n",
                    "        return Session()\n",
                    "class Base:\n",
                    "    def __init__(self): pass\n",
                    "    def make_session(self) -> Session:\n",
                    "        return Session()\n",
                    "class Child(Base):\n",
                    "    def __init__(self):\n",
                    "        super().__init__()\n",
                    "    def run(self, name: str):\n",
                    "        buf = bytearray(b'abc')\n",
                    "        buf.append(1)\n",
                    "        buf.decode()\n",
                    "        buf.encode()\n",
                    "        p = Path('a') / 'b'\n",
                    "        p.read_text()\n",
                    "        (Path('a') / 'b').exists()\n",
                    "        p.bogus()\n",
                    "        greeting = f'hi {name}'\n",
                    "        greeting.upper()\n",
                    "        part = name[1:3]\n",
                    "        part.lower()\n",
                    "        name[1:3].strip()\n",
                    "        with Pool() as s:\n",
                    "            s.query()\n",
                    "            s.missing()\n",
                    "        super().make_session().query()\n",
                    "class UnannotatedAsyncPool:\n",
                    "    async def __aenter__(self):\n",
                    "        return unknown()\n",
                    "async def run_async():\n",
                    "    async with AsyncPool() as s2:\n",
                    "        s2.query()\n",
                    "    async with UnannotatedAsyncPool() as s_bad:\n",
                    "        s_bad.query()\n",
                    "def step() -> Pool:\n",
                    "    return Pool()\n",
                    "def chained():\n",
                    "    step().__enter__().query()\n",
                    "    p2 = Path('a').parent\n",
                    "    p2.exists()\n",
                    "    fn_ref = step().make_session\n",
                    "    fn_ref.query()\n",
                ),
            )],
            &[
                ("ops.py", 16, "super().__init__", "resolved", "", 1),
                ("ops.py", 19, "buf.append", "external", "Python standard library", 1),
                ("ops.py", 20, "buf.decode", "external", "Python standard library", 1),
                ("ops.py", 21, "buf.encode", "unresolved", "", 1),
                ("ops.py", 23, "p.read_text", "external", "Python standard library", 1),
                ("ops.py", 24, "(Path('a') / 'b').exists", "external", "Python standard library", 1),
                ("ops.py", 25, "p.bogus", "unresolved", "", 1),
                ("ops.py", 27, "greeting.upper", "external", "Python standard library", 1),
                ("ops.py", 29, "part.lower", "external", "Python standard library", 1),
                ("ops.py", 30, "name[1:3].strip", "external", "Python standard library", 1),
                ("ops.py", 32, "s.query", "resolved", "", 1),
                ("ops.py", 33, "s.missing", "unresolved", "", 1),
                ("ops.py", 34, "super().make_session().query", "resolved", "", 1),
                ("ops.py", 40, "s2.query", "resolved", "", 1),
                ("ops.py", 42, "s_bad.query", "unresolved", "", 1),
                ("ops.py", 46, "step().__enter__().query", "resolved", "", 1),
                ("ops.py", 48, "p2.exists", "external", "Python standard library", 1),
                ("ops.py", 50, "fn_ref.query", "unresolved", "", 1),
            ],
            &[
                ("", "ops.Base.__init__", "", 1),
                ("", "ops.Session.query", "", 4),
            ],
        ),
    ];
    assert_link_cases(cases);
}

#[test]
fn agnostic_destructuring_callback_and_polymorphic_protocol_dispatch() {
    use acdd_index::languages::manifests::syntax::ReturnTypeSpec;
    assert!(ReturnTypeSpec::parse("django.db.models.QuerySet<Self>").is_ok());
    let mut overflow_impls = String::from(
        "from typing import Protocol\nclass ManyHandler(Protocol):\n    def handle(self): pass\n",
    );
    for idx in 0..9 {
        overflow_impls.push_str(&format!(
            "class Impl{idx}(ManyHandler):\n    def handle(self): pass\n"
        ));
    }
    overflow_impls.push_str("def run_many(m: ManyHandler):\n    m.handle()\n");
    let conn = crate::languages::harness::index_in_memory(&[
        ("overflow.py", &overflow_impls),
        (
            "app.py",
            concat!(
                "from typing import Callable, Protocol\n",
                "class User:\n    def save(self): pass\n",
                "class Repo:\n    def close(self): pass\n",
                "def make_pair() -> tuple[User, Repo]:\n    return (User(), Repo())\n",
                "def run_callback(fn: Callable[[User], None]):\n    fn(User())\n",
                "def destructure_and_callback():\n",
                "    u, r = make_pair()\n",
                "    u.save()\n",
                "    r.close()\n",
                "    run_callback(lambda cb_u: cb_u.save())\n",
                "class Handler(Protocol):\n    def handle(self): pass\n",
                "class EmailHandler(Handler):\n    def handle(self): pass\n",
                "class SmsHandler(Handler):\n    def handle(self): pass\n",
                "def dispatch(h: Handler):\n    h.handle()\n",
            ),
        ),
    ]);
    for expr in ["u.save", "r.close", "cb_u.save"] {
        let (status, evidence): (String, String) = conn
            .query_row(
                "SELECT c.status, v.evidence FROM resolution_coverage c JOIN path_dictionary p ON p.path_id=c.path_id JOIN coverage_expressions x ON x.expression_id=c.expression_id JOIN coverage_evidence v ON v.evidence_id=c.evidence_id WHERE p.path='app.py' AND x.expression=?1",
                [expr],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap_or_else(|e| panic!("missing {expr}: {e}"));
        assert_eq!(status, "resolved", "app.py: {expr} ({evidence})");
    }
    let bounded_possible: i64 = conn
        .query_row(
            "SELECT count(*) FROM edge_occurrences e JOIN path_dictionary p ON p.path_id=e.owner_id JOIN coverage_evidence c ON c.evidence_id=e.confidence_id WHERE p.path='app.py' AND e.kind='possible_calls' AND c.evidence='possible'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(bounded_possible, 2, "Handler has 2 concrete implementors");
    let bounded_inferred: i64 = conn
        .query_row(
            "SELECT count(*) FROM edge_occurrences e JOIN path_dictionary p ON p.path_id=e.owner_id JOIN nodes src ON src.node_hash=e.src_hash JOIN coverage_evidence c ON c.evidence_id=e.confidence_id WHERE p.path='app.py' AND src.name='dispatch' AND e.kind='calls' AND c.evidence='inferred'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        bounded_inferred, 1,
        "dispatch retains abstract contract call"
    );

    let overflow_possible: i64 = conn
        .query_row(
            "SELECT count(*) FROM edge_occurrences e JOIN path_dictionary p ON p.path_id=e.owner_id WHERE p.path='overflow.py' AND e.kind='possible_calls'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        overflow_possible, 0,
        ">8 implementors must not emit truncated possible_calls"
    );
    let (overflow_status, overflow_reason): (String, i64) = conn
        .query_row(
            "SELECT c.status, c.reason_id FROM resolution_coverage c JOIN path_dictionary p ON p.path_id=c.path_id JOIN coverage_expressions x ON x.expression_id=c.expression_id WHERE p.path='overflow.py' AND x.expression='m.handle'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(overflow_status, "unresolved");
    assert_eq!(
        overflow_reason,
        acdd_core::contracts::facts::UnresolvedReason::AnalysisGap.id()
    );
    drop(conn);

    // LS-018 AC-1/AC-2/AC-3: resolved Protocol/ABC classification, dedupe, prod-vs-test, union expansion.
    let mut shared_py = String::from(
        "from typing import Protocol\nclass Shared(Protocol):\n    def close(self): pass\nclass SharedBase(Shared):\n    def close(self): pass\n",
    );
    for idx in 0..9 {
        shared_py.push_str(&format!("class Sub{idx}(SharedBase):\n    pass\n"));
    }
    shared_py.push_str("def close_shared(s: Shared):\n    s.close()\n");

    let fakes_py = String::from(
        "from typing import Protocol\nclass Channel(Protocol):\n    def send(self): pass\nclass RealChannel(Channel):\n    def send(self): pass\ndef prod_send(c: Channel):\n    c.send()\n",
    );
    let mut test_fakes_py = String::from("from fakes import Channel\n");
    for idx in 0..8 {
        test_fakes_py.push_str(&format!(
            "class FakeChannel{idx}(Channel):\n    def send(self): pass\n"
        ));
    }

    let ls018 = crate::languages::harness::index_in_memory(&[
        ("shared.py", &shared_py),
        ("fakes.py", &fakes_py),
        ("tests/test_fakes.py", &test_fakes_py),
        (
            "protocols.py",
            concat!(
                "import typing as t\n",
                "import abc as a\n",
                "from asyncio import Protocol as AsyncProto\n",
                "from typing_extensions import Protocol as ExtProtocol\n",
                "T = t.TypeVar('T')\n",
                "class AliasedProto(t.Protocol):\n    def ping(self): pass\n",
                "class ExtGenericProto(ExtProtocol[T]):\n    def value(self): pass\n",
                "class TransportProto(AsyncProto):\n    def send_data(self): pass\n",
                "class MyTransport(TransportProto):\n    def send_data(self): pass\n",
                "class MetaBase(metaclass=a.ABCMeta):\n    def execute(self): pass\n",
                "class MetaImpl(MetaBase):\n    def execute(self): pass\n",
                "class CommentedMetaBase(\n    # unmatched ( in comment\n    metaclass=a.ABCMeta  # abstract\n):\n    def execute(self): pass\n",
                "class CommentedMetaImpl(CommentedMetaBase):\n    def execute(self): pass\n",
                "class ParenMetaBase(metaclass=(  # why\n    a.ABCMeta)):\n    def execute(self): pass\n",
                "class ParenMetaImpl(ParenMetaBase):\n    def execute(self): pass\n",
                "class ChannelProtocol(t.Protocol):\n    def go(self): pass\n",
                "class SubProto(ChannelProtocol, t.Protocol):\n    def go(self): pass\n",
                "class Concrete(ChannelProtocol):\n    def go(self): pass\n",
                "class Leaf(Concrete):\n    def go(self): pass\n",
                "class HoroshopChannel(ChannelProtocol):\n    def go(self): pass\n",
                "class SharedUnionBase:\n    def ping(self): pass\n",
                "class UnionA(SharedUnionBase):\n    pass\n",
                "class UnionB(SharedUnionBase):\n    pass\n",
                "class UnionA2(UnionA):\n    def ping(self): pass\n",
                "def use_alias(p: AliasedProto[int], e: ExtGenericProto[int]):\n",
                "    p.ping()\n    e.value()\n",
                "def use_union(u: HoroshopChannel | ChannelProtocol):\n",
                "    u.go()\n",
                "def use_shared_union(u: UnionA | UnionB):\n",
                "    u.ping()\n",
            ),
        ),
        (
            "union_overflow.py",
            &format!(
                "{overflow_impls}class DirectHandler(ManyHandler):\n    def handle(self): pass\ndef run_union_overflow(u: DirectHandler | ManyHandler):\n    u.handle()\n"
            ),
        ),
    ]);

    let edge_kind = |path: &str, src: &str, dst: &str| -> String {
        ls018
            .query_row(
                "SELECT e.kind FROM edge_occurrences e JOIN path_dictionary p ON p.path_id=e.owner_id JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash WHERE p.path=?1 AND s.name=?2 AND d.name=?3",
                [path, src, dst],
                |row| row.get(0),
            )
            .unwrap_or_else(|e| panic!("missing edge {path}: {src}->{dst}: {e}"))
    };
    assert_eq!(
        edge_kind("protocols.py", "MyTransport", "TransportProto"),
        "inherits"
    );
    assert_eq!(
        edge_kind("protocols.py", "MetaImpl", "MetaBase"),
        "implements"
    );
    assert_eq!(
        edge_kind("protocols.py", "CommentedMetaImpl", "CommentedMetaBase"),
        "implements"
    );
    assert_eq!(
        edge_kind("protocols.py", "ParenMetaImpl", "ParenMetaBase"),
        "implements"
    );
    assert_eq!(
        edge_kind("protocols.py", "SubProto", "ChannelProtocol"),
        "inherits"
    );
    assert_eq!(
        edge_kind("protocols.py", "Concrete", "ChannelProtocol"),
        "implements"
    );
    assert_eq!(edge_kind("protocols.py", "Leaf", "Concrete"), "inherits");
    let leaf_go_edges: Vec<String> = ls018
        .prepare("SELECT e.kind FROM edge_occurrences e JOIN path_dictionary p ON p.path_id=e.owner_id JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash WHERE p.path='protocols.py' AND s.qualname='protocols.Leaf.go' AND d.qualname='protocols.Concrete.go'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        leaf_go_edges,
        vec!["overrides"],
        "Leaf.go -> Concrete.go must be overrides"
    );

    // 9 subclasses inheriting 1 SharedBase.close dedupe to 1 unique PossibleCalls edge.
    let shared_possible: i64 = ls018
        .query_row(
            "SELECT count(*) FROM edge_occurrences e JOIN path_dictionary p ON p.path_id=e.owner_id WHERE p.path='shared.py' AND e.kind='possible_calls'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        shared_possible, 1,
        "9 subclasses sharing SharedBase.close dedupe to 1"
    );
    let shared_status: String = ls018
        .query_row(
            "SELECT c.status FROM resolution_coverage c JOIN path_dictionary p ON p.path_id=c.path_id JOIN coverage_expressions x ON x.expression_id=c.expression_id WHERE p.path='shared.py' AND x.expression='s.close'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(shared_status, "resolved");

    // 1 prod RealChannel + 8 test FakeChannel -> prod caller sees only RealChannel.
    let prod_possible: i64 = ls018
        .query_row(
            "SELECT count(*) FROM edge_occurrences e JOIN path_dictionary p ON p.path_id=e.owner_id WHERE p.path='fakes.py' AND e.kind='possible_calls'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(prod_possible, 1, "prod caller must exclude is_test fakes");

    // Aliased t.Protocol and typing_extensions.Protocol[T] are subscriptable generics.
    for expr in ["p.ping", "e.value"] {
        let status: String = ls018
            .query_row(
                "SELECT c.status FROM resolution_coverage c JOIN path_dictionary p ON p.path_id=c.path_id JOIN coverage_expressions x ON x.expression_id=c.expression_id WHERE p.path='protocols.py' AND x.expression=?1",
                [expr],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(status, "resolved", "protocols.py: {expr}");
    }

    // Union receiver HoroshopChannel | ChannelProtocol expands exact bounded PossibleCalls.
    let union_targets: Vec<String> = ls018
        .prepare("SELECT d.qualname FROM edge_occurrences e JOIN path_dictionary p ON p.path_id=e.owner_id JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash WHERE p.path='protocols.py' AND s.name='use_union' AND e.kind='possible_calls' ORDER BY d.qualname")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        union_targets,
        vec![
            "protocols.ChannelProtocol.go",
            "protocols.Concrete.go",
            "protocols.HoroshopChannel.go",
            "protocols.Leaf.go",
        ],
        "expected exact bounded expanded targets"
    );
    let union_status: String = ls018
        .query_row(
            "SELECT c.status FROM resolution_coverage c JOIN path_dictionary p ON p.path_id=c.path_id JOIN coverage_expressions x ON x.expression_id=c.expression_id WHERE p.path='protocols.py' AND x.expression='u.go'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(union_status, "ambiguous");

    // Union A | B sharing Base.ping + undeclared A2(A) stays unresolved/NoVerifiedMethod.
    let (shared_u_status, shared_u_reason): (String, i64) = ls018
        .query_row(
            "SELECT c.status, c.reason_id FROM resolution_coverage c JOIN path_dictionary p ON p.path_id=c.path_id JOIN coverage_expressions x ON x.expression_id=c.expression_id WHERE p.path='protocols.py' AND x.expression='u.ping'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(shared_u_status, "unresolved");
    assert_eq!(
        shared_u_reason,
        acdd_core::contracts::facts::UnresolvedReason::NoVerifiedMethod.id()
    );
    let shared_u_targets: Vec<String> = ls018
        .prepare("SELECT d.qualname FROM edge_occurrences e JOIN path_dictionary p ON p.path_id=e.owner_id JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash WHERE p.path='protocols.py' AND s.name='use_shared_union' AND e.kind='possible_calls' ORDER BY d.qualname")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        shared_u_targets,
        vec!["protocols.SharedUnionBase.ping", "protocols.UnionA2.ping"]
    );

    // Union receiver containing ManyHandler widens to unresolved AnalysisGap with 0 PossibleCalls.
    let union_overflow_possible: i64 = ls018
        .query_row(
            "SELECT count(*) FROM edge_occurrences e JOIN path_dictionary p ON p.path_id=e.owner_id JOIN nodes s ON s.node_hash=e.src_hash WHERE p.path='union_overflow.py' AND s.name='run_union_overflow' AND e.kind='possible_calls'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        union_overflow_possible, 0,
        "union nominal overflow must emit 0 possible_calls"
    );
    let (uo_status, uo_reason): (String, i64) = ls018
        .query_row(
            "SELECT c.status, c.reason_id FROM resolution_coverage c JOIN path_dictionary p ON p.path_id=c.path_id JOIN coverage_expressions x ON x.expression_id=c.expression_id WHERE p.path='union_overflow.py' AND x.expression='u.handle'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(uo_status, "unresolved");
    assert_eq!(
        uo_reason,
        acdd_core::contracts::facts::UnresolvedReason::AnalysisGap.id()
    );
    drop(ls018);

    // Configured acdd.yaml file_roles override default path conventions for prod-vs-test filtering.
    let roles_w = fixture_workspace(&[]);
    roles_w.write(
        "acdd.yaml",
        "roots: [app, qa_support]\nfile_roles:\n  test:\n    - qa_support\n  production:\n    - app/tests\n",
    );
    roles_w.write("app/__init__.py", "");
    roles_w.write(
        "app/prod.py",
        concat!(
            "from typing import Protocol\n",
            "class Channel(Protocol):\n    def send(self): pass\n",
            "class RealChannel(Channel):\n    def send(self): pass\n",
            "def prod_send(c: Channel):\n    c.send()\n",
        ),
    );
    roles_w.write(
        "app/tests/prod_impl.py",
        "from app.prod import Channel\nclass ProdImpl(Channel):\n    def send(self): pass\n",
    );
    let mut qa_fakes = String::from("from app.prod import Channel\n");
    for idx in 0..8 {
        qa_fakes.push_str(&format!(
            "class FakeChannel{idx}(Channel):\n    def send(self): pass\n"
        ));
    }
    roles_w.write("qa_support/fakes.py", &qa_fakes);
    roles_w.build();
    let roles_conn = roles_w.open();
    let configured_targets: Vec<String> = roles_conn
        .prepare("SELECT d.qualname FROM edge_occurrences e JOIN path_dictionary p ON p.path_id=e.owner_id JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash WHERE p.path='app/prod.py' AND s.name='prod_send' AND e.kind='possible_calls' ORDER BY d.qualname")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        configured_targets,
        vec!["app.prod.RealChannel.send", "app.tests.prod_impl.ProdImpl.send"],
        "configured file_roles must exclude qa_support fakes and keep declared-production app/tests"
    );
    assert_eq!(
        persisted_status(&roles_conn, "app/prod.py", 7, "c.send"),
        "resolved"
    );
}

#[test]
fn python_structural_protocol_satisfaction_and_overflow() {
    let mut overflow = String::from(
        "from typing import Protocol\nclass Sink(Protocol):\n    def write(self): ...\nclass NomSink(Sink):\n    def write(self): pass\n",
    );
    for idx in 0..9 {
        overflow.push_str(&format!(
            "class DuckSink{idx}:\n    def write(self): pass\n"
        ));
    }
    overflow.push_str("def send(s: Sink):\n    s.write()\n");

    let conn = crate::languages::harness::index_in_memory(&[
        ("overflow.py", &overflow),
        (
            "structural.py",
            concat!(
                "import typing as t\n",
                "from abc import ABC, ABCMeta\n",
                "from external_pkg import ExtBase\n",
                "T = t.TypeVar('T')\n",
                "class ChannelProtocol(t.Protocol):\n",
                "    code: str\n",
                "    def __init__(self, x: int): pass\n",
                "    def open_snapshot(self) -> str:\n",
                "        self._cache = {}\n",
                "        return ''\n",
                "class SubProto(ChannelProtocol, t.Protocol[T]):\n",
                "    @property\n",
                "    def label(self) -> str: ...\n",
                "class EmptyMarker(t.Protocol): pass\n",
                "class AbcContract(ABC):\n",
                "    def ping(self): pass\n",
                "class MetaContract(metaclass=ABCMeta):\n",
                "    def pong(self): pass\n",
                "class ExtProto(ExtBase, t.Protocol):\n",
                "    def ext_op(self): pass\n",
                "class HoroshopChannel:\n",
                "    def __init__(self, code: str):\n",
                "        self.code = code\n",
                "    def open_snapshot(self) -> str:\n",
                "        return self.code\n",
                "class FullSub:\n",
                "    code: str = 'x'\n",
                "    @property\n",
                "    def label(self) -> str:\n",
                "        return self.code\n",
                "    def open_snapshot(self) -> str:\n",
                "        return self.code\n",
                "class Partial:\n",
                "    def open_snapshot(self) -> str:\n",
                "        return ''\n",
                "class NonCallableAttr:\n",
                "    code: str = 'x'\n",
                "    open_snapshot: int = 1\n",
                "class StaticMethodMismatch:\n",
                "    code: str = 'x'\n",
                "    @staticmethod\n",
                "    def open_snapshot() -> str:\n",
                "        return ''\n",
                "class BaseSnap:\n",
                "    code: str = 'x'\n",
                "    def open_snapshot(self) -> str:\n",
                "        return self.code\n",
                "class StaticShadow(BaseSnap):\n",
                "    @staticmethod\n",
                "    def open_snapshot() -> str:\n",
                "        return ''\n",
                "class PropSetterProto(t.Protocol):\n",
                "    @property\n",
                "    def code(self) -> str:\n",
                "        raise NotImplementedError\n",
                "    @code.setter\n",
                "    def code(self, value: str) -> None:\n",
                "        raise NotImplementedError\n",
                "    def open_snapshot(self) -> str: ...\n",
                "class PropSetter:\n",
                "    @property\n",
                "    def code(self) -> str:\n",
                "        return 'p'\n",
                "    @code.setter\n",
                "    def code(self, value: str) -> None:\n",
                "        pass\n",
                "    def open_snapshot(self) -> str:\n",
                "        return self.code\n",
                "class MissingCode:\n",
                "    def open_snapshot(self) -> str:\n",
                "        return ''\n",
                "class ExtBacked(ExtBase):\n",
                "    pass\n",
                "class AbcDuck:\n",
                "    def ping(self): pass\n",
                "class MetaDuck:\n",
                "    def pong(self): pass\n",
                "class ExtDuck:\n",
                "    def ext_op(self): pass\n",
                "def commerce(ch: ChannelProtocol):\n",
                "    ch.open_snapshot()\n",
                "def use_sub(s: SubProto):\n",
                "    s.open_snapshot()\n",
                "def use_prop_setter(p: PropSetterProto):\n",
                "    p.open_snapshot()\n",
                "def use_abc(a: AbcContract):\n",
                "    a.ping()\n",
                "def use_meta(m: MetaContract):\n",
                "    m.pong()\n",
                "def use_ext(e: ExtProto):\n",
                "    e.ext_op()\n",
            ),
        ),
    ]);
    let targets = |path: &str, caller: &str| -> Vec<String> {
        conn.prepare("SELECT d.qualname FROM edge_occurrences e JOIN path_dictionary p ON p.path_id=e.owner_id JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash WHERE p.path=?1 AND s.name=?2 AND e.kind='possible_calls' ORDER BY d.qualname")
            .unwrap()
            .query_map([path, caller], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(
        targets("structural.py", "commerce"),
        vec![
            "structural.BaseSnap.open_snapshot",
            "structural.FullSub.open_snapshot",
            "structural.HoroshopChannel.open_snapshot",
            "structural.PropSetter.open_snapshot",
        ]
    );
    assert_eq!(
        targets("structural.py", "use_prop_setter"),
        vec![
            "structural.BaseSnap.open_snapshot",
            "structural.FullSub.open_snapshot",
            "structural.HoroshopChannel.open_snapshot",
            "structural.PropSetter.open_snapshot",
        ],
        "@property + setter pair must remain Data requirement and candidate capability"
    );
    assert_eq!(
        targets("structural.py", "use_sub"),
        vec!["structural.FullSub.open_snapshot"]
    );
    for caller in ["use_abc", "use_meta", "use_ext"] {
        assert!(targets("structural.py", caller).is_empty(), "{caller}");
    }
    let impl_edges: i64 = conn
        .query_row(
            "SELECT count(*) FROM edge_occurrences e JOIN path_dictionary p ON p.path_id=e.owner_id JOIN nodes s ON s.node_hash=e.src_hash WHERE p.path='structural.py' AND e.kind='implements' AND s.name IN ('HoroshopChannel','FullSub')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(impl_edges, 0, "INV-STRUCTURAL-CALLSITE-GATED");
    assert_eq!(
        targets("overflow.py", "send"),
        vec!["overflow.NomSink.write"],
        "structural overflow must preserve nominal PossibleCalls"
    );
    let overflow_status: String = conn
        .query_row(
            "SELECT c.status FROM resolution_coverage c JOIN path_dictionary p ON p.path_id=c.path_id JOIN coverage_expressions x ON x.expression_id=c.expression_id WHERE p.path='overflow.py' AND x.expression='s.write'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(overflow_status, "resolved");
}
