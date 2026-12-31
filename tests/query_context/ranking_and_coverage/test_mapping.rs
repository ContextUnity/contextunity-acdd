use super::*;

/// Python, Rust, and TypeScript fixture mixing verified call paths, helpers, fixtures, and possible-only dispatch.
fn mapping_fixture() -> Workspace {
    let workspace = Workspace::new();
    workspace.write(
        "service.py",
        "def target(): pass\ndef wrapper(): target()\n",
    );
    workspace.write("tests/test_service.py", "from service import target, wrapper\ndef test_direct(): target()\ndef test_indirect(): wrapper()\n");
    workspace.write(
        "surface.py",
        r#"def covered(): pass
def long_covered(): pass
def cycle_covered(): pass
def diamond_covered(): pass
def helper_only(): pass
def fixture_only(): pass
def possible_only(): pass
def untouched(): pass
def _internal(): pass
def outer():
    def nested(): pass
class Alpha:
    def execute(self): possible_only()
class Beta:
    def execute(self): possible_only()
def dispatch(condition):
    if condition:
        receiver = Alpha()
    else:
        receiver = Beta()
    receiver.execute()
"#,
    );
    workspace.write("tests/test_surface.py", r#"import pytest
from surface import covered, long_covered, cycle_covered, diamond_covered, helper_only, fixture_only, dispatch
def helper_six(): long_covered()
def helper_five(): helper_six()
def helper_four(): helper_five()
def helper_three(): helper_four()
def helper_two(): helper_three()
def helper_one(): helper_two()
def cycle_a(): cycle_b()
def cycle_b():
    cycle_a()
    cycle_covered()
def route_a(): diamond_covered()
def route_z(): diamond_covered()
def unused_helper(): helper_only()
@pytest.fixture
def prepared_surface(): fixture_only()
def test_covered(): covered()
def test_long(): helper_one()
def test_cycle(): cycle_a()
def test_diamond():
    route_z()
    route_a()
def test_possible(): dispatch(True)
"#);
    workspace.write("application.py", "def test_noncase(): pass\n");
    workspace.write("tests/test_decoy.py", "def untouched(): pass\n");
    #[cfg(feature = "lang-rust")]
    workspace.write(
        "src/visibility.rs",
        r#"pub fn rust_covered() {}
pub fn rust_untouched() {}
pub(crate) fn rust_crate_only() {}
mod inner {
    pub(super) fn rust_parent_only() {}
    pub fn rust_declared_public() {}
    fn rust_private() {}
}
#[cfg(test)]
fn rust_helper() { rust_covered(); }
#[test]
fn rust_case() { rust_helper(); }
#[tokio::test]
async fn rust_async_case() { rust_helper(); }
"#,
    );
    #[cfg(feature = "lang-typescript")]
    {
        workspace.write(
            "src/visibility.ts",
            r#"export function ts_covered() {}
export function ts_untouched() {}
export function false_covered() {}
function ts_named() {}
export { ts_named as named };
export default function ts_default() {}
function ts_internal() {}
export function same() {}
function outer() {
    function same() {}
}
{
    function same() {}
}
export class Twin {
    duplicate() {}
}
{
    class Twin {
        duplicate() {}
    }
}
export class Visible {
    public ts_public_member() {}
    ts_implicit_member() {}
    private ts_private_member() {}
    protected ts_protected_member() {}
    #ts_hash_private() {}
    static #ts_static_hash_private() {}
}
"#,
        );
        workspace.write(
            "tests/visibility.test.ts",
            r#"import { test, beforeEach } from 'node:test';
import { ts_covered, false_covered } from '../src/visibility';
function ts_helper() { ts_covered(); }
beforeEach(function ts_fixture() { ts_helper(); });
test('covered', function ts_case() { ts_helper(); });
function shadowed(test: Function) {
    test('ordinary callback', function ts_noncase() {});
}
{
    const test = (name: string, fn: Function) => {};
    test('shadowed callback', function shadowed_callback() { false_covered(); });
}
"#,
        );
    }
    workspace.build();
    workspace
}

fn declared_public_expectations() -> Vec<(&'static str, bool)> {
    let mut visibility = vec![
        ("surface.py:covered", true),
        ("surface.py:untouched", true),
        ("surface.py:_internal", false),
        ("nested", false),
        ("application.py:test_noncase", true),
    ];
    #[cfg(feature = "lang-rust")]
    visibility.extend([
        ("rust_covered", true),
        ("rust_untouched", true),
        ("rust_declared_public", true),
        ("rust_crate_only", false),
        ("rust_parent_only", false),
        ("rust_private", false),
    ]);
    #[cfg(feature = "lang-typescript")]
    visibility.extend([
        ("ts_covered", true),
        ("ts_untouched", true),
        ("ts_named", true),
        ("ts_default", true),
        ("ts_internal", false),
        ("ts_public_member", true),
        ("ts_implicit_member", true),
        ("ts_private_member", false),
        ("ts_protected_member", false),
        ("ts_hash_private", false),
        ("src/visibility.ts:8", true),
        ("src/visibility.ts:10", false),
        ("ts_static_hash_private", false),
        ("false_covered", true),
        ("src/visibility.ts:13", false),
        ("src/visibility.ts:15", true),
        ("src/visibility.ts:16", true),
        ("src/visibility.ts:19", false),
        ("src/visibility.ts:20", false),
    ]);
    visibility
}

#[test]
fn test_mapping_marks_direct_evidence_and_keeps_case_to_target_orientation() {
    let mut failures = Vec::new();
    let workspace = mapping_fixture();
    let conn = workspace.open();
    let node = |selector: &str| crate::common::select_node(&conn, selector).unwrap();
    let inbound = acdd_code::spectrum::traversal::tests_paged_with_path(
        &conn,
        "target",
        None,
        "inbound",
        &options(10),
    )
    .unwrap();
    let items = inbound["nodes"]["items"].as_array().unwrap();
    let direct = items
        .iter()
        .find(|item| item["name"] == "test_direct")
        .unwrap();
    assert_eq!(direct["connection"]["relation"], "direct");
    assert_eq!(direct["connection"]["edge_kind"], "calls");
    assert_eq!(direct["path"], "tests/test_service.py");
    assert!(direct["connection"].get("path").is_none());
    let indirect = items
        .iter()
        .find(|item| item["name"] == "test_indirect")
        .unwrap();
    if indirect["connection"]["relation"] != "transitive" {
        failures.push(format!("verified indirect relation: {indirect}"));
    }
    assert!(indirect["connection"].get("path").is_none());
    let outbound = acdd_code::spectrum::traversal::tests_paged_with_path(
        &conn,
        "test_direct",
        None,
        "outbound",
        &options(10),
    )
    .unwrap();
    let target = outbound["nodes"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["name"] == "target")
        .unwrap();
    assert_eq!(target["connection"]["relation"], "direct");
    let mut full = options(10);
    full.detail = Detail::Full;
    let full_inbound = acdd_code::spectrum::traversal::tests_paged_with_path(
        &conn, "target", None, "inbound", &full,
    )
    .unwrap();
    let direct = full_inbound["nodes"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["name"] == "test_direct")
        .unwrap();
    assert_eq!(direct["connection"]["path"], "tests/test_service.py");
    if target["connection"]["call_path"]
        != serde_json::json!([
            node("tests/test_service.py:test_direct")["id"],
            node("service.py:target")["id"]
        ])
    {
        failures.push(format!(
            "outbound path must retain case-to-target orientation: {target}"
        ));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn test_mapping_does_not_invent_transitive_paths_and_hydrates_exact_call_paths() {
    let mut failures = Vec::new();
    let workspace = mapping_fixture();
    let conn = workspace.open();
    let node = |selector: &str| crate::common::select_node(&conn, selector).unwrap();
    for detail in [Detail::Compact, Detail::Full] {
        let mut query = options(100);
        query.detail = detail;
        for (selector, case, path) in [
            (
                "service.py:target",
                "test_direct",
                vec!["tests/test_service.py:test_direct", "service.py:target"],
            ),
            (
                "service.py:target",
                "test_indirect",
                vec![
                    "tests/test_service.py:test_indirect",
                    "service.py:wrapper",
                    "service.py:target",
                ],
            ),
            (
                "surface.py:covered",
                "test_covered",
                vec!["tests/test_surface.py:test_covered", "surface.py:covered"],
            ),
            (
                "surface.py:long_covered",
                "test_long",
                vec![
                    "tests/test_surface.py:test_long",
                    "tests/test_surface.py:helper_one",
                    "tests/test_surface.py:helper_two",
                    "tests/test_surface.py:helper_three",
                    "tests/test_surface.py:helper_four",
                    "tests/test_surface.py:helper_five",
                    "tests/test_surface.py:helper_six",
                    "surface.py:long_covered",
                ],
            ),
            (
                "surface.py:cycle_covered",
                "test_cycle",
                vec![
                    "tests/test_surface.py:test_cycle",
                    "tests/test_surface.py:cycle_a",
                    "tests/test_surface.py:cycle_b",
                    "surface.py:cycle_covered",
                ],
            ),
            (
                "surface.py:diamond_covered",
                "test_diamond",
                vec![
                    "tests/test_surface.py:test_diamond",
                    "tests/test_surface.py:route_a",
                    "surface.py:diamond_covered",
                ],
            ),
        ] {
            let found = acdd_code::spectrum::traversal::tests_paged_with_path(
                &conn, selector, None, "inbound", &query,
            )
            .unwrap();
            let expected = Value::Array(
                path.iter()
                    .map(|selector| node(selector)["id"].clone())
                    .collect(),
            );
            match found["nodes"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["name"] == case)
            {
                Some(item)
                    if item["connection"]["call_path"] == expected
                        && item["test_role"] == "test_case" =>
                {
                    let verified = item["connection"]["verified_call_path_nodes"]
                        .as_array()
                        .expect("ordered verified call-path nodes");
                    if verified.len() != path.len() {
                        failures.push(format!(
                            "{detail:?} {case} hydrated path length: {verified:?}"
                        ));
                    } else {
                        for (verified_node, selector) in verified.iter().zip(&path) {
                            let canonical = node(selector);
                            for field in ["id", "name", "path", "line"] {
                                if verified_node[field] != canonical[field] {
                                    failures.push(format!(
                                        "{detail:?} {case} hydrated {field} for {selector}: {verified_node}"
                                    ));
                                }
                            }
                            if let Some(role) = canonical["details"]["test_role"].as_str() {
                                if verified_node["test_role"] != role {
                                    failures.push(format!(
                                        "{detail:?} {case} supplied role for {selector}: {verified_node}"
                                    ));
                                }
                            } else if verified_node.get("test_role").is_some() {
                                failures.push(format!(
                                    "{detail:?} {case} invented role for {selector}: {verified_node}"
                                ));
                            }
                        }
                    }
                    if case == "test_long" {
                        let markdown = acdd::format::render_for_operation(
                            &found,
                            acdd::format::OutputFormat::Markdown,
                            "code_map_tests",
                            None,
                            acdd::format::OperationKind::Navigation,
                        );
                        let breadcrumb = markdown
                            .split("Verified call path:")
                            .nth(1)
                            .expect("verified breadcrumb");
                        let names = [
                            "test_long",
                            "helper_one",
                            "helper_two",
                            "helper_three",
                            "helper_four",
                            "helper_five",
                            "helper_six",
                            "long_covered",
                        ];
                        let positions = names
                            .iter()
                            .map(|name| breadcrumb.find(name).expect("path node name"))
                            .collect::<Vec<_>>();
                        assert!(
                            positions.windows(2).all(|pair| pair[0] < pair[1]),
                            "{breadcrumb}"
                        );
                        assert!(breadcrumb.contains("test_case"), "{breadcrumb}");
                        assert!(breadcrumb.contains("test_helper"), "{breadcrumb}");
                        assert!(breadcrumb.contains("(target)"), "{breadcrumb}");

                        let query_md = acdd::format::render_for_operation(
                            &found,
                            acdd::format::OutputFormat::Markdown,
                            "code_map_query",
                            None,
                            acdd::format::OperationKind::Navigation,
                        );
                        assert_eq!(
                            query_md.replacen("# code_map_query", "# code_map_tests", 1),
                            markdown,
                            "code_map_query(tests) must match code_map_tests Markdown 1:1"
                        );
                        let json = acdd::format::render_for_operation(
                            &found,
                            acdd::format::OutputFormat::Json,
                            "code_map_query",
                            None,
                            acdd::format::OperationKind::Navigation,
                        );
                        assert_eq!(serde_json::from_str::<Value>(&json).unwrap(), found);
                    }
                }
                other => failures.push(format!(
                    "{detail:?} {case} exact path expected={expected}, actual={other:?}"
                )),
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn test_mapping_assigns_test_roles_and_language_profile_call_paths() {
    let mut failures = Vec::new();
    let workspace = mapping_fixture();
    let conn = workspace.open();
    let node = |selector: &str| crate::common::select_node(&conn, selector).unwrap();
    let mut roles = vec![
        ("tests/test_service.py:test_direct", Some("test_case")),
        ("tests/test_surface.py:helper_one", Some("test_helper")),
        ("tests/test_surface.py:unused_helper", Some("test_helper")),
        (
            "tests/test_surface.py:prepared_surface",
            Some("test_fixture"),
        ),
        ("application.py:test_noncase", None),
        ("tests/test_decoy.py:untouched", Some("test_helper")),
    ];
    #[cfg(feature = "lang-rust")]
    roles.extend([
        ("rust_case", Some("test_case")),
        ("rust_async_case", Some("test_case")),
        ("rust_helper", Some("test_helper")),
    ]);
    #[cfg(feature = "lang-typescript")]
    roles.extend([
        ("ts_case", Some("test_case")),
        ("ts_helper", Some("test_helper")),
        ("ts_fixture", Some("test_fixture")),
        ("ts_noncase", Some("test_helper")),
        ("shadowed_callback", Some("test_helper")),
    ]);
    for (selector, role) in roles {
        let selected = node(selector);
        if selected["details"]["test_role"].as_str() != role {
            failures.push(format!("{selector} role={role:?}: {selected}"));
        }
    }
    let mut language_paths: Vec<Vec<&str>> = Vec::new();
    #[cfg(feature = "lang-rust")]
    language_paths.extend([
        vec!["rust_case", "rust_helper", "rust_covered"],
        vec!["rust_async_case", "rust_helper", "rust_covered"],
    ]);
    #[cfg(feature = "lang-typescript")]
    language_paths.push(vec!["ts_case", "ts_helper", "ts_covered"]);
    for path in language_paths {
        let expected = Value::Array(
            path.iter()
                .map(|selector| node(selector)["id"].clone())
                .collect(),
        );
        let found = acdd_code::spectrum::traversal::tests_paged_with_path(
            &conn,
            path.last().unwrap(),
            None,
            "inbound",
            &options(100),
        )
        .unwrap();
        let case_id = node(path[0])["id"].clone();
        if !found["nodes"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| {
                item["id"] == case_id
                    && item["test_role"] == "test_case"
                    && item["connection"]["call_path"] == expected
            })
        {
            failures.push(format!(
                "language-profile verified path expected={expected}: {found}"
            ));
        }
    }
    assert_eq!(failures, Vec::<String>::new(), "{}", failures.join("\n"));
}

#[test]
fn test_mapping_declared_public_surface_and_non_verified_evidence_boundaries() {
    let mut failures = Vec::new();
    let workspace = mapping_fixture();
    let conn = workspace.open();
    let node = |selector: &str| crate::common::select_node(&conn, selector).unwrap();
    let visibility = declared_public_expectations();
    for (selector, public) in &visibility {
        let selected = node(selector);
        if selected["details"]["is_public"].as_bool().unwrap_or(false) != *public {
            failures.push(format!("{selector} declared-public={public}: {selected}"));
        }
    }
    let source =
        SourceOptions::resolve(&ResponsePolicy::default(), Some(false), None, None, 0).unwrap();
    let dispatch = crate::explain_default(
        &conn,
        workspace.root(),
        "surface.py:dispatch",
        reader::ExplainDirection::Outgoing,
        &options(100),
        &source,
    )
    .unwrap();
    let possible = dispatch["outgoing"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|edge| edge["kind"] == "possible_calls")
        .collect::<Vec<_>>();
    assert_eq!(
        possible.len(),
        2,
        "fixture must exercise real ambiguous dispatch: {dispatch}"
    );
    assert!(possible.iter().all(|edge| edge["confidence"] == "possible"));
    for selector in [
        "surface.py:helper_only",
        "surface.py:fixture_only",
        "surface.py:possible_only",
        "surface.py:untouched",
    ] {
        let found = acdd_code::spectrum::traversal::tests_paged_with_path(
            &conn,
            selector,
            None,
            "inbound",
            &options(100),
        )
        .unwrap();
        if found["nodes"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["connection"].get("call_path").is_some())
        {
            failures.push(format!(
                "non-case/possible-only evidence must not establish verified coverage: {found}"
            ));
        }
    }
    let shadowed = acdd_code::spectrum::traversal::tests_paged_with_path(
        &conn,
        "src/visibility.ts:false_covered",
        None,
        "inbound",
        &options(100),
    )
    .unwrap();
    if shadowed["nodes"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| {
            item["name"] == "shadowed_callback" && item["connection"].get("call_path").is_some()
        })
    {
        failures.push(format!(
            "a block-shadowed runner must not establish verified coverage: {shadowed}"
        ));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn test_mapping_untested_public_surface_pages_and_cross_file_roots() {
    let visibility = declared_public_expectations();
    let mut failures = Vec::new();
    let workspace = mapping_fixture();
    let conn = workspace.open();
    let node = |selector: &str| crate::common::select_node(&conn, selector).unwrap();
    // Test roots outside the selected production path still establish coverage.
    for limit in [1, 100] {
        let mut query = options(limit);
        let mut untested = BTreeSet::new();
        loop {
            let analysis =
                crate::common::analyze_summary(&conn, "surface.py", None, &query).unwrap();
            let page = &analysis["untested_public_surface"];
            let Some(items) = page["items"].as_array() else {
                failures.push(format!("missing public-surface diagnostic: {analysis}"));
                break;
            };
            untested.extend(
                items
                    .iter()
                    .map(|item| item["id"].as_str().unwrap().to_owned()),
            );
            if !continue_page(&mut query, page) {
                break;
            }
        }
        for (selector, expected) in [
            ("surface.py:covered", false),
            ("surface.py:long_covered", false),
            ("surface.py:cycle_covered", false),
            ("surface.py:diamond_covered", false),
            ("surface.py:helper_only", true),
            ("surface.py:fixture_only", true),
            ("surface.py:possible_only", true),
            ("surface.py:untouched", true),
            ("surface.py:_internal", false),
            ("nested", false),
        ] {
            if untested.contains(node(selector)["id"].as_str().unwrap()) != expected {
                failures.push(format!(
                    "limit={limit} {selector} untested={expected}: {untested:?}"
                ));
            }
        }
    }
    for (selector, public) in visibility {
        let selected = node(selector);
        if selected["path"] == "surface.py" {
            continue;
        }
        let analysis = crate::common::analyze_summary(
            &conn,
            selected["path"].as_str().unwrap(),
            None,
            &options(100),
        )
        .unwrap();
        let expected = public && selector != "rust_covered" && selector != "ts_covered";
        let actual = analysis["untested_public_surface"]["items"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item["id"] == selected["id"]));
        if actual != expected {
            failures.push(format!("{selector} untested={expected}: {analysis}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn test_mapping_uses_lexical_fallback_when_no_test_edges_exist() {
    let workspace = Workspace::new();
    workspace.write("service.py", "def ChannelSyncEntry(): pass\n");
    workspace.write(
        "tests/test_service.py",
        "def test_ChannelSyncEntry(): pass\n",
    );
    workspace.build();
    let conn = workspace.open();
    let inbound = acdd_code::spectrum::traversal::tests_paged_with_path(
        &conn,
        "ChannelSyncEntry",
        None,
        "inbound",
        &options(10),
    )
    .unwrap();
    assert_eq!(inbound["discovery_method"], "lexical_fallback");
    assert_eq!(inbound["nodes"]["total"], 1);
    assert_eq!(
        inbound["nodes"]["items"][0]["name"],
        "test_ChannelSyncEntry"
    );
    let lexical = &inbound["nodes"]["items"][0];
    assert_eq!(lexical["test_role"], "test_case");
    assert!(lexical["connection"].get("call_path").is_none());
    assert!(lexical["connection"]
        .get("verified_call_path_nodes")
        .is_none());
    let markdown = acdd::format::render_for_operation(
        &inbound,
        acdd::format::OutputFormat::Markdown,
        "code_map_query",
        None,
        acdd::format::OperationKind::Navigation,
    );
    assert!(
        markdown.contains("Lexical fallback is unverified")
            && markdown.contains("Supplied role")
            && !markdown.contains("Verified call path"),
        "{markdown}"
    );
    let analysis = crate::common::analyze_summary(&conn, "service.py", None, &options(10)).unwrap();
    let id = crate::common::select_node(&conn, "ChannelSyncEntry").unwrap()["id"].clone();
    assert!(analysis["untested_public_surface"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["id"] == id));
}

#[test]
fn test_mapping_places_direct_evidence_before_earlier_transitive_tests() {
    let workspace = Workspace::new();
    workspace.write(
        "service.py",
        "def target(): pass\ndef wrapper(): target()\n",
    );
    workspace.write(
        "tests/a_test_service.py",
        "from service import wrapper\ndef test_indirect(): wrapper()\n",
    );
    workspace.write(
        "tests/z_test_service.py",
        "from service import target\ndef test_direct(): target()\n",
    );
    workspace.build();
    let conn = workspace.open();
    let first = acdd_code::spectrum::traversal::tests_paged_with_path(
        &conn,
        "target",
        None,
        "inbound",
        &options(1),
    )
    .unwrap();
    assert_eq!(first["nodes"]["items"][0]["name"], "test_direct");
    assert_eq!(
        first["nodes"]["items"][0]["connection"]["relation"],
        "direct"
    );
    assert_eq!(first["nodes"]["total"], 2);
    let mut next = options(1);
    next.offset = 1;
    next.generation = Some(first["nodes"]["generation"].as_str().unwrap().to_owned());
    let second = acdd_code::spectrum::traversal::tests_paged_with_path(
        &conn, "target", None, "inbound", &next,
    )
    .unwrap();
    assert_eq!(second["nodes"]["items"][0]["name"], "test_indirect");
    assert_eq!(
        second["nodes"]["items"][0]["connection"]["relation"],
        "transitive"
    );
    for (page, path) in [
        (
            &first,
            vec!["tests/z_test_service.py:test_direct", "service.py:target"],
        ),
        (
            &second,
            vec![
                "tests/a_test_service.py:test_indirect",
                "service.py:wrapper",
                "service.py:target",
            ],
        ),
    ] {
        let expected = Value::Array(
            path.iter()
                .map(|selector| crate::common::select_node(&conn, selector).unwrap()["id"].clone())
                .collect(),
        );
        assert_eq!(
            page["nodes"]["items"][0]["connection"]["call_path"],
            expected
        );
        assert_eq!(page["nodes"]["items"][0]["test_role"], "test_case");
    }
}

#[test]
fn analyze_cycles_option_and_explain_direction_filtering() {
    let workspace = navigation_workspace();
    let conn = workspace.open();

    let summary_no_cycles =
        crate::common::analyze_summary(&conn, "pkg", None, &options(10)).unwrap();
    assert_eq!(summary_no_cycles["cycles"]["omitted"], true);

    // analyze with include_cycles = Some(true)
    let summary_with_cycles =
        crate::common::analyze_summary(&conn, "pkg", Some(true), &options(10)).unwrap();
    assert!(summary_with_cycles["cycles"]["omitted"].is_null());
    assert!(summary_with_cycles["cycles"]["total"].is_number());

    // explain direction filtering
    let source =
        SourceOptions::resolve(&ResponsePolicy::default(), Some(false), None, None, 0).unwrap();
    let empty_root = std::path::Path::new(".");
    let both = crate::explain_symbol(
        &conn,
        empty_root,
        "a",
        reader::ExplainDirection::Both,
        true,
        &options(10),
        &source,
    )
    .unwrap();
    assert!(both["incoming"]["total"].as_u64().unwrap() >= 1);
    assert!(both["outgoing"]["total"].as_u64().unwrap() >= 1);
    assert!(both["incoming"]["omitted"].is_null());
    assert!(both["outgoing"]["omitted"].is_null());

    let incoming_only = crate::explain_symbol(
        &conn,
        empty_root,
        "a",
        reader::ExplainDirection::Incoming,
        true,
        &options(10),
        &source,
    )
    .unwrap();
    assert!(incoming_only["incoming"]["total"].as_u64().unwrap() >= 1);
    assert!(incoming_only["incoming"]["omitted"].is_null());
    assert_eq!(incoming_only["outgoing"]["omitted"], true);

    let outgoing_only = crate::explain_symbol(
        &conn,
        empty_root,
        "a",
        reader::ExplainDirection::Outgoing,
        true,
        &options(10),
        &source,
    )
    .unwrap();
    assert_eq!(outgoing_only["incoming"]["omitted"], true);
    assert!(outgoing_only["outgoing"]["total"].as_u64().unwrap() >= 1);
    assert!(outgoing_only["outgoing"]["omitted"].is_null());
}

#[test]
fn tests_reports_unresolved_references_in_symbol_scope() {
    let workspace = navigation_workspace();
    let conn = workspace.open();
    let res = acdd_code::spectrum::traversal::tests_paged_with_path(
        &conn,
        "test_one",
        None,
        "inbound",
        &options(10),
    )
    .unwrap();
    assert!(res["unresolved_references"].as_u64().unwrap() >= 1);
    assert!(res["scope"]
        .as_str()
        .unwrap()
        .contains("unresolved reference(s)"));
}

#[test]
fn coverage_page_contract_matrix() {
    let workspace = navigation_workspace();
    let conn = workspace.open();
    for case in ["single_reference", "seventeen_references"] {
        match case {
            "single_reference" => {
                let inspected = reader::inspect_paged_with_path(
                    &conn,
                    "target_func",
                    None,
                    false,
                    &options(10),
                )
                .unwrap();
                let coverage = &inspected["coverage"];
                assert!(coverage["total"].as_u64().unwrap() >= 1);
                let item = &coverage["items"][0];
                assert_eq!(item["expression"], "unresolved_dependency");
                assert!(item.get("evidence").is_none());
                assert!(item.get("path").is_none());
                assert_eq!(item["status"], "unresolved");
                assert!(coverage["statuses"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|s| { s["status"] == "unresolved" && s["total"].as_u64().unwrap() > 0 }));
                let mut full = options(10);
                full.detail = Detail::Full;
                let detailed =
                    reader::inspect_paged_with_path(&conn, "target_func", None, false, &full)
                        .unwrap();
                assert_eq!(detailed["coverage"]["total"], coverage["total"]);
                assert!(detailed["coverage"]["items"][0]["evidence"].is_string());
                assert_eq!(detailed["coverage"]["items"][0]["path"], "target.py");
            }
            "seventeen_references" => {
                let mut query = options(4);
                let mut references = Vec::new();
                loop {
                    let result = reader::inspect_paged_with_path(
                        &conn,
                        "coverage_matrix_seventeen_references",
                        None,
                        false,
                        &query,
                    )
                    .unwrap();
                    let coverage = &result["coverage"];
                    assert_eq!(coverage["total"], 17);
                    assert_eq!(
                        coverage["statuses"],
                        serde_json::json!([{"status":"unresolved","total":17}])
                    );
                    references.extend(
                        coverage["items"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|item| item["expression"].as_str().unwrap().to_owned()),
                    );
                    if !continue_page(&mut query, coverage) {
                        break;
                    }
                }
                assert_eq!(
                    references,
                    (0..17)
                        .map(|i| format!("missing_{i:02}"))
                        .collect::<Vec<_>>()
                );
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn coverage_is_opt_in_and_snippet_preserves_source_continuation() {
    let workspace = Workspace::new();
    let mut code = String::from("def target():\n");
    for i in 0..45 {
        code.push_str(&format!("    missing_{i:02}()\n"));
    }
    workspace.write("code.py", &code);
    workspace.build();
    let conn = workspace.open();
    let policy = ResponsePolicy::default();
    let source = SourceOptions::resolve(&policy, Some(true), Some(0), Some(35), 0).unwrap();
    let inspect = crate::inspect_symbol(
        &conn,
        workspace.root(),
        "target",
        CoverageOptions::default(),
        &source,
        &options(30),
    )
    .unwrap();
    conn.authorizer(Some(|context: AuthContext<'_>| match context.action {
        AuthAction::Read {
            table_name: "resolution_coverage",
            column_name,
        } if !matches!(
            column_name,
            "line" | "path_id" | "expression_id" | "evidence_id" | "reason_id"
        ) =>
        {
            Authorization::Deny
        }
        _ => Authorization::Allow,
    }));
    let compact =
        crate::inspect_default(&conn, workspace.root(), "target", &source, &options(30)).unwrap();
    assert!(compact.get("coverage").is_none());
    assert_eq!(compact["analysis_gaps"]["total"], 0);
    let explained = crate::explain_symbol(
        &conn,
        workspace.root(),
        "target",
        reader::ExplainDirection::Both,
        true,
        &options(30),
        &source,
    )
    .unwrap();
    assert!(explained.get("coverage").is_none());
    assert!(crate::inspect_symbol(
        &conn,
        workspace.root(),
        "target",
        CoverageOptions {
            include_coverage: true,
        },
        &source,
        &options(30),
    )
    .is_err());
    let snippet = symbols::snippet_paged_with_response_budget(
        &conn,
        workspace.root(),
        "target",
        None,
        &SourceOptions::resolve(&policy, Some(true), Some(0), None, 0).unwrap(),
        &options(30),
        policy.max_output_bytes,
    )
    .unwrap();
    assert_eq!(snippet["source"], code);
    assert_eq!(snippet["node"], inspect["node"]);
    assert!(snippet.get("coverage").is_none());
    assert!(snippet.get("documents").is_none());
    let before = serde_json::to_vec(&inspect).unwrap().len();
    let after = serde_json::to_vec(&snippet).unwrap().len();
    assert!(after < before, "snippet {after} versus inspect {before}");
    workspace.write("code.py", "def target(): pass\n");
    assert!(symbols::snippet_paged_with_response_budget(
        &conn,
        workspace.root(),
        "target",
        None,
        &SourceOptions::resolve(&policy, Some(true), Some(0), None, 0).unwrap(),
        &options(30),
        policy.max_output_bytes,
    )
    .is_err());
}
