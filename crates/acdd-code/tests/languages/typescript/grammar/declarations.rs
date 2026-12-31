use super::*;
#[test]
fn receiver_binding_contract_matrix() {
    for (source, expression, expected) in [
("class Worker { work() {} } function run() { const client = new Worker(); client.work(); }", "client.work", true),
("class Worker { work() {} } function run() { const client: Worker = new Worker(); const alias = client; alias.work(); }", "alias.work", true),
("function run() { const client = {work() {}}; client.work(); }", "client.work", true),
("class Worker { work() {} } function run() { const client = new Worker(); client.work(); }", "client.work", true),
("class Worker { work() {} } function run() { let client: Worker; client.work(); }", "client.work", false),
("class Worker { work() {} } function run() { const client: Worker = client.work(); }", "client.work", false)] {
        assert_eq!(resolves(source, expression), expected, "{source}: {expression}");
    }
}

#[test]
fn inherited_methods_select_actual_overrides_and_reject_parent_cycles() {
    assert!(resolves(
        "class Base { work() {} } class Worker extends Base {} function run() { const client = new Worker(); client.work(); }",
        "client.work"
    ));
    let source = "class Base { work() {} } class Worker extends Base { work() {} } function run() { const client = new Worker(); client.work(); }";
    let graph = linked("service.ts", "typescript", source);
    let facts = &graph.facts;
    assert!(graph
        .edges
        .iter()
        .any(|edge| edge.kind == "calls" && edge.evidence == "client.work"));
    let expected = facts
        .nodes
        .iter()
        .find(|node| node.qualname.ends_with(".Worker.work"))
        .unwrap()
        .id
        .clone();
    assert!(graph.edges.iter().any(|edge| edge.kind == "calls"
        && edge.evidence == "client.work"
        && edge.dst == expected));
    assert!(!resolves(
        "class A extends B {} class B extends A { work() {} } function run() { const client = new A(); client.work(); }",
        "client.work"
    ));
}

#[test]
fn declaration_type_contract_matrix() {
    let mut cases = Vec::new();
    for (source, expression) in [
        (
            "class Worker { work() {} }\n/** @param {Worker} client */\nfunction run(client) { client.work(); }",
            "client.work",
        ),
        (
            "class Worker { work() {} }\n/** @returns {Worker} */\nfunction make() { return new Worker(); }\nfunction run() { const client = make(); client.work(); }",
            "client.work",
        ),
    ] {
        cases.push(("service.js", "javascript", source.to_owned(), vec![expression], Vec::new()));
    }
    for (path, language, declaration, expected) in [
        (
            "service.js",
            "javascript",
            "/**\n * @param {Worker} client\n * @returns {Worker}\n */\nfunction make(client) { client.work(); return client; }",
            "resolved",
        ),
        (
            "service.ts",
            "typescript",
            "/**\n * @param {Other} client\n * @returns {Other}\n */\nfunction make(client: Worker): Worker { client.work(); return client; }",
            "resolved",
        ),
        (
            "service.js",
            "javascript",
            "/**\n * @param {Worker} client\n * @returns {Worker}\n * @returns {Other}\n */\nfunction make(client) { client.work(); return client; }",
            "unresolved",
        ),
        (
            "service.js",
            "javascript",
            "/**\n * @param {Worker} client\n * @returns {Worker}\n */\nasync function make(client) { client.work(); return client; }",
            "unresolved",
        ),
    ] {
        cases.push((path, language, format!("class Worker {{ work() {{}} }} class Other {{}}\n{declaration}\nconst output = make(new Worker()); output.work();"), Vec::new(), vec![("client.work", "resolved"), ("output.work", expected)]));
    }
    for (path, language, source, calls, coverage) in cases {
        let graph = linked(path, language, &source);
        for expression in calls {
            assert!(
                graph
                    .edges
                    .iter()
                    .any(|edge| edge.kind == "calls" && edge.evidence == expression),
                "{source}: {expression}"
            );
        }
        for (expression, status) in coverage {
            let rows: Vec<_> = graph
                .coverage
                .iter()
                .filter(|row| row.expression == expression)
                .collect();
            assert!(!rows.is_empty(), "{source}: {expression}");
            assert!(
                rows.iter().all(|row| crate::support::has_outcome(
                    &row.status,
                    &row.evidence,
                    status
                )),
                "{source}: {rows:#?}"
            );
        }
    }
}

#[test]
fn factory_return_contract_matrix() {
    let mut cases: Vec<(String, &str, bool)> = [
("class Worker { work() {} } function run() { (new Worker()).work(); }", "(new Worker()).work", true),
("class Worker { work() {} } function make(): Worker { return new Worker(); } function run() { make().work(); }", "make().work", true),
("class Worker { work() {} } function run() { Worker().work(); }", "Worker().work", false),
("class Worker { work() {} } function make() { return new Worker(); } function wrap() { const result = make(); return result; } function run() { const client = wrap(); client.work(); }", "client.work", true),
("class Worker { work() {} } const make = () => new Worker(); function run() { const client = make(); client.work(); }", "client.work", true),
("class Worker { work() {} } function make() { return wrap(); } function wrap() { return make(); } function run() { const client = make(); client.work(); }", "client.work", false),
("class Worker { work() {} } function make(flag) { if (flag) return new Worker(); return unknown(); } function run() { const client = make(true); client.work(); }", "client.work", false),
("class Worker { work() {} } function make(flag) { if (flag) return new Worker(); } function run() { const client = make(true); client.work(); }", "client.work", false),
("class Worker { work() {} } function make() { return new Worker(); } function run() { const client = make(); client.work(); }", "client.work", true)].into_iter().map(|(source, expression, expected)| (source.to_owned(), expression, expected)).collect();
    cases.extend([
        "async function make() { return new Worker(); }",
        "async function make(): Worker { return new Worker(); }",
        "const make = async () => new Worker();",
        "function* make(): Worker { return new Worker(); }",
        "class Factory { static async make(): Worker { return new Worker(); } } const make = Factory.make;",
    ].into_iter().map(|factory| (format!("class Worker {{ work() {{}} }} {factory} function run() {{ const client = make(); client.work(); }}"), "client.work", false)));
    for (source, expression, expected) in cases {
        assert_eq!(
            resolves(&source, expression),
            expected,
            "{source}: {expression}"
        );
    }
}

#[test]
fn generic_containers_prove_only_documented_container_members() {
    let members = "push pop shift unshift slice splice indexOf includes join map filter forEach reduce find findIndex some every flat flatMap";
    let member_calls = members
        .split_whitespace()
        .map(|member| format!("items.{member}();"))
        .collect::<String>();
    for annotation in ["Array<Worker>", "Worker[]", "Array<Array<Worker>>"] {
        let source = format!(
            "class Worker {{ work() {{}} }} function run() {{ const items: {annotation} = []; {member_calls} items.work(); }}"
        );
        let graph = linked("generic.ts", "typescript", &source);
        for member in members.split_whitespace() {
            assert!(
                graph
                    .coverage(&format!("items.{member}"))
                    .any(|row| row.status == "external"
                        && row.evidence.contains("JavaScript/Web platform")),
                "{annotation}: {member}"
            );
        }
        assert!(!graph.edges.iter().any(|edge| edge.evidence == "items.work"));
    }
    let source =
        "class Array<T> { custom() {} } function run() { const items: Array<string> = unknown(); items.map(); }";
    let graph = linked("shadow.ts", "typescript", source);
    assert!(graph.statuses("items.map").contains(&"unresolved"));
    let source = "function Array<T>() { return unknown(); } function run() { const items: Array<string> = unknown(); items.map(); }";
    let graph = linked("function-shadow.ts", "typescript", source);
    assert!(graph.statuses("items.map").contains(&"unresolved"));
}

#[test]
fn static_dispatch_contract_matrix() {
    let source = "class Worker { instance() {} static associated() {} static runStatic() { this.instance(); this.associated(); } runInstance() { this.instance(); this.associated(); } }";
    let graph = linked("static.ts", "typescript", source);
    let facts = &graph.facts;
    for edge in graph.edges.iter().filter(|edge| edge.kind == "calls") {
        let owner = facts.nodes.iter().find(|node| node.id == edge.src).unwrap();
        let target = facts.nodes.iter().find(|node| node.id == edge.dst).unwrap();
        assert_eq!(
            owner.details["is_static"], target.details["is_static"],
            "{} -> {}",
            owner.qualname, target.qualname
        );
    }
    assert_eq!(
        graph
            .edges
            .iter()
            .filter(|edge| edge.kind == "calls")
            .count(),
        2
    );
    for (source, expression, expected) in [
("class Worker { work() {} make(): Worker { return new Worker(); } } function run() { const client = Worker.make(); client.work(); }", "client.work", false),
("class Worker { work() {} static make(): Worker { return new Worker(); } } function run() { const client = Worker.make(); client.work(); }", "client.work", true)] {
        assert_eq!(resolves(source, expression), expected, "{source}");
    }
    let conn = crate::languages::harness::index_in_memory(&[(
        "view.ts",
        r#"
class View {
  instanceMethod(): HTMLElement {
    return document.createElement("div");
  }
  static make(): HTMLElement {
    return document.createElement("div");
  }
  static run() {
    const leaked = this.instanceMethod();
    leaked.appendChild(document.createElement("span"));
    const built = this.make();
    built.appendChild(document.createElement("span"));
  }
}
"#,
    )]);
    for (expression, expected, origin) in [
        ("leaked.appendChild", "unresolved", None),
        ("built.appendChild", "external", Some("builtin:web_api")),
    ] {
        let (status, evidence) = persisted_coverage(&conn, "view.ts", None, expression);
        assert_eq!(status, expected, "{expression}: {evidence}");
        if let Some(origin) = origin {
            assert!(evidence.contains(origin), "{expression}: {evidence}");
        }
    }
    drop(conn);
}

#[test]
fn typescript_optional_call_keeps_its_persisted_expression() {
    let conn = crate::languages::harness::index_in_memory(&[(
        "optional.ts",
        "const client: { run(): void } = { run() {} };\nclient?.run();",
    )]);
    let expressions: Vec<String> = conn.prepare(
        "SELECT (SELECT expression FROM coverage_expressions WHERE expression_id=c.expression_id) FROM resolution_coverage c WHERE (SELECT path FROM path_dictionary WHERE path_id=c.path_id)='optional.ts' AND c.line=2",
    ).unwrap().query_map([], |row| row.get(0)).unwrap()
        .map(Result::unwrap).collect();
    assert!(
        expressions
            .iter()
            .any(|expression| expression == "client?.run"),
        "TypeScript keeps the original optional call expression: {expressions:?}"
    );
    assert!(
        !expressions
            .iter()
            .any(|expression| expression == "client.run"),
        "JavaScript-only normalization must not rewrite TypeScript coverage: {expressions:?}"
    );
    drop(conn);
}

#[test]
fn finite_standard_static_members_require_unshadowed_globals() {
    for (source, expected) in [
        (
            "function run() { Number.isFinite(1); Reflect.get({}, 'x'); crypto.randomUUID(); document.createElement('div'); window.addEventListener('click', () => {}); }",
            "external",
        ),
        (
            "function run(Number, Reflect, crypto, document, window) { Number.isFinite(1); Reflect.get({}, 'x'); crypto.randomUUID(); document.createElement('div'); window.addEventListener('click', () => {}); }",
            "unresolved",
        ),
    ] {
        let graph = linked("static.ts", "typescript", source);
        for expression in [
            "Number.isFinite",
            "Reflect.get",
            "crypto.randomUUID",
            "document.createElement",
            "window.addEventListener",
        ] {
            assert!(
                graph
                    .coverage
                    .iter()
                    .any(|row| row.expression == expression && crate::support::has_outcome(&row.status, &row.evidence, expected)),
                "{expression}: {graph:#?}"
            );
        }
    }
    let graph = ExtractorHarness::for_lang("typescript")
        .at_path("comment-require.ts")
        .linked("function run(document) { document.createElement('div'); } // require");
    assert!(
        graph.coverage.iter().any(|row| {
            row.expression == "document.createElement"
                && crate::support::has_outcome(&row.status, &row.evidence, "unresolved")
        }),
        "shadowed document must stay unresolved even when a comment mentions require: {graph:#?}"
    );
    let graph = ExtractorHarness::for_lang("typescript")
        .at_path("unknown.ts")
        .linked("Number.noSuchMember(); Reflect.noSuchMember(); crypto.noSuchMember();");
    for expression in [
        "Number.noSuchMember",
        "Reflect.noSuchMember",
        "crypto.noSuchMember",
    ] {
        assert!(
            graph.coverage.iter().any(|row| row.expression == expression
                && crate::support::has_outcome(&row.status, &row.evidence, "unresolved")),
            "{expression}: {graph:#?}"
        );
    }
}

#[test]
fn persisted_constructor_field_matrix() {
    let conn = crate::languages::harness::index_in_memory(&[
        (
            "table.ts",
            r#"
class TableView {
  constructor(element: HTMLElement) {
    this.tbody = element;
    this.activeRow = null;
  }
  render() {
    this.tbody.appendChild(document.createElement("tr"));
    this.activeRow.select();
  }
}
"#,
        ),
        (
            "later.ts",
            r#"
class LaterTableView {
  constructor(element: HTMLElement) {
    this.tbody = element;
  }
  reset(element: HTMLElement) {
    this.tbody = element;
  }
  touch() {
    this.tbody += 1;
  }
  render() {
    this.tbody.appendChild(document.createElement("tr"));
  }
}
"#,
        ),
    ]);
    // Verify tbody and activeRow are indexed as fields under TableView
    let mut stmt = conn.prepare("SELECT name, kind, qualname FROM nodes WHERE path_id=(SELECT path_id FROM path_dictionary WHERE path='table.ts') AND kind='field' ORDER BY name").unwrap();
    let fields: Vec<(String, String, String)> = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();

    assert_eq!(
        fields,
        vec![
            (
                "activeRow".to_string(),
                "field".to_string(),
                "table.TableView.activeRow".to_string()
            ),
            (
                "tbody".to_string(),
                "field".to_string(),
                "table.TableView.tbody".to_string()
            ),
        ],
        "fields in nodes table: {fields:?}"
    );

    for (path, expression, expected, origin) in [
        (
            "table.ts",
            "this.tbody.appendChild",
            "external",
            Some("builtin:web_api"),
        ),
        ("table.ts", "this.activeRow.select", "unresolved", None),
        (
            "later.ts",
            "this.tbody.appendChild",
            "external",
            Some("builtin:web_api"),
        ),
    ] {
        let (status, evidence) = persisted_coverage(&conn, path, None, expression);
        assert_eq!(status, expected, "{path}: {expression}: {evidence}");
        if let Some(origin) = origin {
            assert!(evidence.contains(origin), "{path}: {evidence}");
        }
    }
    drop(stmt);
    drop(conn);
}

#[test]
fn typescript_destructuring_callback_and_interface_polymorphism_matrix() {
    let mut overflow_ts = String::from("interface ManyRenderer { render(): void; }\n");
    for idx in 0..9 {
        overflow_ts.push_str(&format!(
            "class Impl{idx} implements ManyRenderer {{ render() {{}} }}\n"
        ));
    }
    overflow_ts.push_str("function drawMany(m: ManyRenderer) { m.render(); }\n");
    let conn = crate::languages::harness::index_in_memory(&[
        ("overflow.ts", overflow_ts.as_str()),
        (
            "transitive.ts",
            r#"
interface Base { go(): void; }
interface Sub extends Base {}
class X implements Sub { go() {} }
class Y extends X { go() {} }
function callBase(b: Base) { b.go(); }
interface CycA extends CycB { tick(): void; }
interface CycB extends CycA {}
class CycImpl implements CycA { tick() {} }
function callCyc(c: CycA) { c.tick(); }
"#,
        ),
        (
            "app.ts",
            r#"
class User { save() {} }
class Ctx { user: User; constructor() { this.user = new User(); } }
function withUser(cb: (u: User) => void) {}
function run() {
  const { user } = new Ctx();
  user.save();
  withUser((cbUser) => cbUser.save());
}
interface Renderer { render(): void; }
class HtmlRenderer implements Renderer { render() {} }
class JsonRenderer implements Renderer { render() {} }
function draw(r: Renderer) { r.render(); }
"#,
        ),
    ]);
    for expr in ["user.save", "cbUser.save"] {
        let (status, evidence): (String, String) = conn
            .query_row(
                "SELECT c.status, v.evidence FROM resolution_coverage c JOIN path_dictionary p ON p.path_id=c.path_id JOIN coverage_expressions x ON x.expression_id=c.expression_id JOIN coverage_evidence v ON v.evidence_id=c.evidence_id WHERE p.path='app.ts' AND x.expression=?1",
                [expr],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap_or_else(|e| panic!("missing {expr}: {e}"));
        assert_eq!(status, "resolved", "app.ts: {expr} ({evidence})");
    }
    let bounded_possible: i64 = conn
        .query_row(
            "SELECT count(*) FROM edge_occurrences e JOIN path_dictionary p ON p.path_id=e.owner_id JOIN coverage_evidence c ON c.evidence_id=e.confidence_id WHERE p.path='app.ts' AND e.kind='possible_calls' AND c.evidence='possible'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(bounded_possible, 2, "Renderer has 2 concrete implementors");
    let overflow_possible: i64 = conn
        .query_row(
            "SELECT count(*) FROM edge_occurrences e JOIN path_dictionary p ON p.path_id=e.owner_id WHERE p.path='overflow.ts' AND e.kind='possible_calls'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(overflow_possible, 0, ">8 implementors must widen cleanly");
    let (overflow_status, overflow_reason): (String, i64) = conn
        .query_row(
            "SELECT c.status, c.reason_id FROM resolution_coverage c JOIN path_dictionary p ON p.path_id=c.path_id JOIN coverage_expressions x ON x.expression_id=c.expression_id WHERE p.path='overflow.ts' AND x.expression='m.render'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(overflow_status, "unresolved");
    assert_eq!(
        overflow_reason,
        acdd_core::contracts::facts::UnresolvedReason::AnalysisGap.id()
    );
    let transitive_targets: Vec<String> = conn
        .prepare("SELECT d.qualname FROM edge_occurrences e JOIN path_dictionary p ON p.path_id=e.owner_id JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash WHERE p.path='transitive.ts' AND s.name='callBase' AND e.kind='possible_calls' ORDER BY d.qualname")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        transitive_targets,
        vec!["transitive.X.go", "transitive.Y.go"],
        "TS transitive nominal implementors through Sub extends Base and Y extends X"
    );
}

#[test]
fn typescript_structural_interface_satisfaction_matrix() {
    let conn = crate::languages::harness::index_in_memory(&[(
        "structural.ts",
        r#"
import { EventEmitter } from "events";
export interface Channel {
  openSnapshot(): string;
  label?: string;
  opts: { nested: string; deep(): void };
}
export interface SubChannel extends Channel {}
export interface ExtChannel extends EventEmitter { openSnapshot(): string; }
export interface Empty {}
export interface AllOpt { maybe?: string; run?(): void; }
export interface Callable { (x: number): void; run(): void; }
export interface SubCallable extends Callable {}
export interface Constructable { new (x: string): object; run(): void; }
export interface Indexable { [k: string]: unknown; run(): void; }

export class HoroshopChannel {
  opts = { nested: "x", deep() {} };
  openSnapshot() { return "ok"; }
}
export class PartialChannel {
  openSnapshot() { return "partial"; }
}
export class PrivateChannel {
  opts = { nested: "x", deep() {} };
  private openSnapshot() { return "priv"; }
}
export class ProtectedChannel {
  opts = { nested: "x", deep() {} };
  protected openSnapshot() { return "prot"; }
}
export class HashPrivateChannel {
  opts = { nested: "x", deep() {} };
  #openSnapshot() { return "hash"; }
}
export class PrivateField {
  private opts = { nested: "x", deep() {} };
  openSnapshot() { return "pf"; }
}
export class ProtectedField {
  protected opts = { nested: "x", deep() {} };
  openSnapshot() { return "protf"; }
}
export class OptionalFieldImpl {
  opts?: { nested: string; deep(): void };
  openSnapshot() { return "opt"; }
}
export class StaticChannel {
  opts = { nested: "x", deep() {} };
  static openSnapshot() { return "static"; }
}
export class CallImpl {
  run() {}
}

declare class Ambient {
  run(): void;
}
class Over {
  go(x: number): void;
  go(x: string): void;
  go(x: unknown) {}
}
type Alias = { size: number; run(): void };

export function callChannel(c: Channel) { return c.openSnapshot(); }
export function callSub(c: SubChannel) { return c.openSnapshot(); }
export function callExt(c: ExtChannel) { return c.openSnapshot(); }
export function callEmpty(c: Empty) { return c; }
export function callAllOpt(c: AllOpt) { return c.run?.(); }
export function callCallable(c: Callable) { c.run(); }
export function callSubCallable(c: SubCallable) { c.run(); }
export function callConstructable(c: Constructable) { c.run(); }
export function callIndexable(c: Indexable) { c.run(); }
callChannel(null as unknown as Channel);
callSub(null as unknown as SubChannel);
"#,
    )]);
    let possible = |caller: &str| -> Vec<String> {
        conn.prepare("SELECT d.qualname FROM edge_occurrences e JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash WHERE s.name=?1 AND e.kind='possible_calls' ORDER BY d.qualname")
            .unwrap()
            .query_map([caller], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(
        possible("callChannel"),
        vec!["structural.HoroshopChannel.openSnapshot"]
    );
    assert_eq!(
        possible("callSub"),
        vec!["structural.HoroshopChannel.openSnapshot"]
    );
    for neg in [
        "callExt",
        "callEmpty",
        "callAllOpt",
        "callCallable",
        "callSubCallable",
        "callConstructable",
        "callIndexable",
    ] {
        assert!(
            possible(neg).is_empty(),
            "{neg} must emit 0 structural edges"
        );
    }

    let has_node = |qualname: &str| -> bool {
        let count: i64 = conn
            .query_row(
                "SELECT count(*) FROM nodes WHERE qualname=?1",
                [qualname],
                |row| row.get(0),
            )
            .unwrap();
        count > 0
    };
    for excluded in ["structural.Channel.nested", "structural.Channel.deep"] {
        assert!(
            !has_node(excluded),
            "nested object_type member {excluded} must be excluded"
        );
    }
    for preserved in [
        "structural.Channel.openSnapshot",
        "structural.Channel.label",
        "structural.Channel.opts",
        "structural.Ambient.run",
        "structural.Over.go",
        "structural.Alias.size",
        "structural.Alias.run",
    ] {
        assert!(
            has_node(preserved),
            "preserved member {preserved} must stay indexed"
        );
    }
    let label_opt: String = conn
        .query_row(
            "SELECT COALESCE(json_extract(details, '$.is_optional'), 'false') FROM nodes WHERE qualname='structural.Channel.label'",
            [],
            |row| {
                let v = row.get_ref(0)?;
                Ok(match v {
                    rusqlite::types::ValueRef::Integer(i) => i.to_string(),
                    rusqlite::types::ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
                    _ => "other".into(),
                })
            },
        )
        .unwrap();
    assert_eq!(
        label_opt, "1",
        "label?: string must record is_optional=true"
    );

    let unmodeled_count: i64 = conn
        .query_row(
            "SELECT count(*) FROM nodes WHERE qualname IN ('structural.Callable','structural.Constructable','structural.Indexable') AND json_extract(details, '$.has_unmodeled_signatures') = 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(unmodeled_count, 3);

    let page = acdd_core::response::QueryOptions {
        limit: 100,
        offset: 0,
        detail: acdd_core::response::Detail::Compact,
        generation: None,
    };
    let rules = vec!["dead_tails.unreachable".to_owned()];
    let lint = acdd_code::spectrum::lint::run_lint_with_diff(
        &conn,
        &acdd_code::spectrum::lint::LintRequest {
            target: Some("structural.ts"),
            paths: None,
            categories: Some(&[acdd_code::lint_contract::LintCategory::DeadTails]),
            rule_ids: Some(&rules),
            minimum_severity: Some(acdd_code::lint_contract::LintSeverity::Warn),
            architecture: None,
            workspace_root: None,
            page: &page,
        },
        None,
    )
    .expect("dead_tails lint");
    let unreachable: Vec<&str> = lint["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["symbol"].as_str())
        .collect();
    assert!(
        !unreachable
            .iter()
            .any(|sym| sym.contains("HoroshopChannel.openSnapshot")),
        "structurally called HoroshopChannel.openSnapshot must not be unreachable: {unreachable:?}"
    );
}
