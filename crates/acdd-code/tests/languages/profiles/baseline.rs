use super::*;
use acdd_code::languages::{self, LanguageProfile, SyntaxGrammarSpec};
use acdd_code::semantic::types::model::ValueFlowFacts;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    time::{Duration, UNIX_EPOCH},
};

fn compacted_details(details: &Value, kind: &str, remove_column: bool) -> Value {
    let Value::Object(details) = details else {
        return details.clone();
    };
    let mut details = details.clone();
    // The delivered baseline predates structured annotations: compare their declared text.
    for key in ["receiver_type", "impl_trait", "alias_target"] {
        if let Some(text) = details.get(key).and_then(|v| v.get("text")).cloned() {
            details.insert(key.to_owned(), text);
        }
    }
    if let Some(types) = details
        .get_mut("param_types")
        .and_then(Value::as_object_mut)
    {
        for annotation in types.values_mut() {
            if annotation.is_object() {
                *annotation = annotation["text"].clone();
            }
        }
    }
    details.retain(|key, value| {
        !((key == "column" && remove_column)
            || (key == "is_method" && kind == "method" && value == &json!(true))
            || ((key == "async"
                || key == "default_export"
                || key == "generic_impl"
                || key == "is_method"
                || key == "is_public"
                || key == "is_static")
                && value == &json!(false))
            || ((key == "bases" || key == "receiver" || key == "receiver_name") && value.is_null())
            || (key == "value_flow" && value.is_null())
            || ((key == "bindings" || key == "rebindings")
                && value.as_array().is_some_and(Vec::is_empty))
            || ((key == "decorators" || key == "bases")
                && value.as_array().is_some_and(Vec::is_empty))
            || ((key == "doc" || key == "receiver" || key == "receiver_name")
                && value.as_str().is_some_and(str::is_empty))
            || key == "cognitive_complexity"
            || key == "call_sites"
            || key == "return_type"
            || key == "params"
            || key == "param_bindings"
            || key == "max_nesting_depth"
            || (key == "param_types" && value.as_object().is_some_and(serde_json::Map::is_empty)))
    });
    if details.is_empty() {
        Value::Null
    } else {
        Value::Object(details)
    }
}

fn compacted_public_facts(facts: &Value) -> Value {
    let mut facts = facts.clone();
    if let Some(files) = facts.as_object_mut() {
        for facts in files.values_mut() {
            if let Some(obj) = facts.as_object_mut() {
                obj.remove("statement_fingerprints");
            }
            let Some(nodes) = facts["nodes"].as_array_mut() else {
                continue;
            };
            let mut declarations_per_line = std::collections::HashMap::new();
            for node in nodes.iter() {
                if node["kind"] == "module" {
                    continue;
                }
                *declarations_per_line
                    .entry(node["line"].as_u64().unwrap_or_default())
                    .or_insert(0usize) += 1;
            }
            for node in nodes {
                let kind = node["kind"].as_str().unwrap_or_default().to_owned();
                let line = node["line"].as_u64().unwrap_or_default();
                let remove_column = matches!(kind.as_str(), "function" | "method")
                    && declarations_per_line.get(&line) == Some(&1);
                node["details"] = compacted_details(&node["details"], &kind, remove_column);
            }
        }
    }
    facts
}

fn baseline() -> Value {
    serde_json::from_str(include_str!("../fixtures/three_tier/pre_refactor.json")).unwrap()
}

const SOURCES: &[(&str, &[u8])] = &[
    (
        "forge-mcp.yaml",
        include_bytes!("../fixtures/three_tier/forge-mcp.yaml"),
    ),
    (
        "src/helper.py",
        include_bytes!("../fixtures/three_tier/src/helper.py"),
    ),
    (
        "src/helper.rs",
        include_bytes!("../fixtures/three_tier/src/helper.rs"),
    ),
    (
        "src/helper.ts",
        include_bytes!("../fixtures/three_tier/src/helper.ts"),
    ),
    (
        "src/lib.rs",
        include_bytes!("../fixtures/three_tier/src/lib.rs"),
    ),
    (
        "src/main.py",
        include_bytes!("../fixtures/three_tier/src/main.py"),
    ),
    (
        "src/main.ts",
        include_bytes!("../fixtures/three_tier/src/main.ts"),
    ),
];

fn public_facts() -> Value {
    let mut public = serde_json::Map::new();
    for &(path, bytes) in SOURCES {
        let language = match path.rsplit('.').next().unwrap() {
            "py" => "python",
            "rs" => "rust",
            "ts" => "typescript",
            _ => continue,
        };
        let facts = ExtractorHarness::for_lang(language)
            .at_path(path)
            .extract(std::str::from_utf8(bytes).unwrap());
        public.insert(path.into(), serde_json::to_value(facts).unwrap());
    }
    Value::Object(public)
}

fn expected_public_facts(baseline: &Value) -> Value {
    let mut expected = baseline["public_extraction"].clone();
    let caller = expected["src/lib.rs"]["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|node| node["id"] == "rs:src/lib.rs:4:caller")
        .unwrap();
    let inner_worker = &mut caller["details"]["value_flow"]["bindings"][2];
    inner_worker.as_object_mut().unwrap().remove("conditional");
    inner_worker["value"] = json!({
        "kind": "scoped",
        "value": {"kind": "unknown"},
        "body_end": {"line": 15, "column": 5}
    });
    let run = expected["src/helper.rs"]["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|node| node["id"] == "rs:src/helper.rs:4:run")
        .unwrap();
    run["details"]["value_flow"]["bindings"] = json!([{
        "name": "self",
        "position": {"line": 4, "column": 20},
        "value": {"kind": "annotated", "type_expr": {
            "kind": "applied", "base": "&", "args": [{"kind": "named", "name": "Self"}]
        }}
    }]);
    // `invoke(worker)`-style value arguments and `const alias = worker` are recorded as value_position references.
    let references = expected["src/main.ts"]["references"]
        .as_array_mut()
        .unwrap();
    let call = references
        .iter()
        .position(|reference| reference["expression"] == "worker.run" && reference["line"] == 15)
        .unwrap();
    let mut argument = references[call].clone();
    argument["expression"] = json!("worker");
    argument["column"] = json!(37);
    argument["receiver_hint"] = json!({"kind": "value_position"});
    references.insert(call + 2, argument);
    let alias_pos = references
        .iter()
        .position(|reference| reference["expression"] == "alias.run" && reference["line"] == 7)
        .unwrap();
    references.insert(
        alias_pos,
        json!({
            "source": "ts:src/main.ts:5:nested",
            "expression": "worker",
            "kind": "references",
            "line": 6,
            "column": 22,
            "alias": null,
            "module": null,
            "dynamic": false,
            "receiver_hint": {"kind": "value_position"}
        }),
    );
    expected["src/helper.rs"]["references"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "source": "rs:src/helper.rs:9:make",
            "expression": "Worker",
            "kind": "references",
            "line": 10,
            "column": 4,
            "alias": null,
            "module": null,
            "dynamic": false,
            "receiver_hint": {"kind": "value_position"}
        }));
    // `caller` tail-returns `worker` and returns `scalar`, both recorded as value-position references.
    let rs_refs = expected["src/lib.rs"]["references"].as_array_mut().unwrap();
    let rs_tail_pos = rs_refs
        .iter()
        .position(|reference| reference["line"].as_u64().is_some_and(|l| l > 14))
        .unwrap_or(rs_refs.len());
    rs_refs.insert(
        rs_tail_pos,
        json!({
            "source": "rs:src/lib.rs:4:caller",
            "expression": "worker",
            "kind": "references",
            "line": 14,
            "column": 8,
            "alias": null,
            "module": null,
            "dynamic": false,
            "receiver_hint": {"kind": "value_position"}
        }),
    );
    let rs_pos = rs_refs
        .iter()
        .position(|reference| reference["line"].as_u64().is_some_and(|l| l > 16))
        .unwrap_or(rs_refs.len());
    rs_refs.insert(
        rs_pos,
        json!({
            "source": "rs:src/lib.rs:4:caller",
            "expression": "scalar",
            "kind": "references",
            "line": 16,
            "column": 12,
            "alias": null,
            "module": null,
            "dynamic": false,
            "receiver_hint": {"kind": "value_position"}
        }),
    );
    // `alias = worker` in Python is recorded as a value-position reference.
    let py_refs = expected["src/main.py"]["references"]
        .as_array_mut()
        .unwrap();
    let py_pos = py_refs
        .iter()
        .position(|reference| reference["line"].as_u64().is_some_and(|l| l > 8))
        .unwrap_or(py_refs.len());
    py_refs.insert(
        py_pos,
        json!({
            "source": "py:src/main.py:7:nested",
            "expression": "worker",
            "kind": "references",
            "line": 8,
            "column": 16,
            "alias": null,
            "module": null,
            "dynamic": false,
            "receiver_hint": {"kind": "value_position"}
        }),
    );
    expected
}

#[test]
fn baseline_public_extraction() {
    let baseline = baseline();
    for (case_id, actual, expected) in [
        (
            "format",
            &baseline["format"],
            json!("forge-three-tier-baseline-v1"),
        ),
        (
            "release",
            &baseline["release"]["t2_commit"],
            json!("04b11483d0cf180bb0a896c2a2f5ca2818f43bb9"),
        ),
        (
            "commitments",
            &baseline["snapshot"]["commitments"],
            baseline["same_root_repeat"]["commitments"].clone(),
        ),
        (
            "metadata",
            &baseline["snapshot"]["metadata"],
            baseline["same_root_repeat"]["metadata"].clone(),
        ),
    ] {
        assert_eq!(
            actual, &expected,
            "delivered_baseline_metadata_and_source_bytes_are_bound: {case_id}"
        );
    }

    for source in baseline["sources"].as_array().unwrap() {
        let path = source["path"].as_str().unwrap();
        let bytes = SOURCES.iter().find(|(name, _)| *name == path).unwrap().1;
        assert_eq!(
            bytes.len() as u64,
            source["size"].as_u64().unwrap(),
            "{path}"
        );
        assert_eq!(
            hex::encode(Sha256::digest(bytes)),
            source["sha256"].as_str().unwrap(),
            "{path}"
        );
    }

    let expected = &baseline["public_extraction"];
    let caller = expected["src/lib.rs"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["id"] == "rs:src/lib.rs:4:caller")
        .unwrap();
    let inner_worker = &caller["details"]["value_flow"]["bindings"][2];
    assert_eq!(inner_worker["position"], json!({"line": 13, "column": 23}));
    assert_eq!(inner_worker["conditional"], true);

    let run = expected["src/helper.rs"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["id"] == "rs:src/helper.rs:4:run")
        .unwrap();
    assert!(run["details"]["value_flow"]["bindings"].is_null());

    let expected = expected_public_facts(&baseline);
    let mut public = public_facts();
    for (path, facts) in public.as_object().unwrap() {
        assert!(
            facts["errors"].as_array().unwrap().is_empty(),
            "{path}: {}",
            facts["errors"]
        );
        let language = match path.rsplit('.').next().unwrap() {
            "py" => "python",
            "rs" => "rust",
            "ts" => "typescript",
            _ => unreachable!(),
        };
        for node in facts["nodes"].as_array().unwrap() {
            assert_eq!(node["path"], path.as_str());
            assert_eq!(node["language"], language);
            assert!(node["line"].as_u64().unwrap() > 0);
            assert!(node["end_line"].as_u64().unwrap() >= node["line"].as_u64().unwrap());
            if let Some(flow) = node["details"].get("value_flow") {
                let flow: ValueFlowFacts = serde_json::from_value(flow.clone()).unwrap();
                assert!(!flow.fact_limit_exceeded, "{path}: {flow:?}");
            }
            assert_ne!(node["details"], json!({}));
        }
    }
    let expected_module_import = json!({
        "source": "module:src/lib.rs",
        "expression": "crate::helper",
        "kind": "imports",
        "line": 1,
        "column": 0,
        "alias": "helper",
        "module": "crate::helper",
        "dynamic": false,
    });
    let module_imports: Vec<_> = public["src/lib.rs"]["references"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|reference| {
            !expected["src/lib.rs"]["references"]
                .as_array()
                .unwrap()
                .contains(reference)
        })
        .cloned()
        .collect();

    assert_eq!(
        module_imports,
        std::slice::from_ref(&expected_module_import)
    );
    public["src/lib.rs"]["references"]
        .as_array_mut()
        .unwrap()
        .retain(|reference| reference != &expected_module_import);
    assert_eq!(
        compacted_public_facts(&expected),
        compacted_public_facts(&public)
    );
}

#[cfg(feature = "lang-vue")]
#[test]
fn vue_template_references_preserve_order() {
    let facts = ExtractorHarness::for_lang("vue")
        .at_path("order.vue")
        .extract("<script setup>const left = 1; const right = 2;</script>\n<template>{{ left + right }}</template>");
    assert!(facts.errors.is_empty(), "{:?}", facts.errors);
    let references: Vec<_> = facts
        .references
        .iter()
        .filter(|reference| reference.source.starts_with("template_scope:"))
        .map(|reference| reference.expression.as_str())
        .collect();
    assert_eq!(references, ["right", "left"]);
}

fn commitment_fixture() -> PersistedWorkspaceHarness {
    let workspace = crate::languages::PersistedWorkspaceHarness::new();
    for source in baseline()["sources"].as_array().unwrap() {
        let path = source["path"].as_str().unwrap();
        let bytes = SOURCES.iter().find(|(name, _)| *name == path).unwrap().1;
        workspace.write(path, std::str::from_utf8(bytes).unwrap());
        fs::File::options()
            .write(true)
            .open(workspace.path(path))
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(
                UNIX_EPOCH + Duration::from_nanos(source["mtime_ns"].as_u64().unwrap()),
            ))
            .unwrap();
    }
    workspace
}

fn domain_commitments(conn: &rusqlite::Connection) -> Vec<(String, Option<String>, String)> {
    conn.prepare("SELECT domain,p.path,CASE WHEN typeof(digest)='blob' THEN lower(hex(digest)) ELSE digest END FROM domain_commitments d LEFT JOIN path_dictionary p ON p.path_id=d.owner_id ORDER BY domain,p.path").unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect()
}

#[test]
fn current_commitment_domains_are_stable_across_repeated_real_builds() {
    let workspace = commitment_fixture();
    workspace.build();
    let conn = workspace.open();
    acdd_code::store::commitments::verify(&conn).unwrap();
    let actual = domain_commitments(&conn);
    let domains: BTreeSet<_> = actual
        .iter()
        .filter(|(_, owner, _)| owner.is_none())
        .map(|(domain, _, _)| domain.as_str())
        .collect();
    assert_eq!(domains, "source_inventory files nodes edges local_facts edge_occurrences dependencies shared_owners errors resolution_coverage coverage_owner_language coverage_language_counts doc_sections node_search_postings node_search_config doc_search_postings doc_search_config".split_whitespace().collect());

    drop(conn);
    workspace.build();
    let repeated = workspace.open();
    acdd_code::store::commitments::verify(&repeated).unwrap();
    assert_eq!(actual, domain_commitments(&repeated));

    // Exact dd221198 complexity & statement-fingerprint parity checks (W4 #2238/#2241).
    let fp_map = |lang: &str, path: &str, src: &str| {
        let mut facts = ExtractorHarness::for_lang(lang).at_path(path).extract(src);
        let fps = facts.take_fingerprints();
        (facts, fps)
    };
    let complexity = |facts: &acdd_code::models::Facts, name: &str| {
        let node = facts.nodes.iter().find(|n| n.name == name).unwrap();
        node.detail_get(acdd_code::models::details::NodeDetailKey::COGNITIVE_COMPLEXITY)
            .and_then(|v| v.as_u64())
    };
    let skels = |fps: &[acdd_code::models::CallableFingerprints], name: &str| {
        fps.iter()
            .find(|fp| fp.node_id.as_str().ends_with(&format!(":{name}")))
            .map(|fp| {
                fp.statements
                    .iter()
                    .map(|s| (s.hash, s.skeleton_hash))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    #[cfg(feature = "lang-kotlin")]
    {
        let (facts, fps) = fp_map(
            "kotlin",
            "k.kt",
            "fun k(a: Int): Int {\n  do { println(a) } while (a > 0)\n  return 1\n}\nfun w(a: Int): Int {\n  val local = a + 1\n  when (local) {\n    1 -> println(\"one\")\n    else -> println(\"other\")\n  }\n  return local\n}\nfun w2(b: Int): Int {\n  val other = b + 1\n  when (other) {\n    1 -> println(\"one\")\n    else -> println(\"other\")\n  }\n  return other\n}\n",
        );
        assert_eq!(complexity(&facts, "k"), Some(1));
        assert_eq!(
            skels(&fps, "k"),
            vec![(0x815cef22308e669d, 0x399a5bf5d3f41708)]
        );
        assert_eq!(complexity(&facts, "w"), None);
        assert_eq!(
            skels(&fps, "w"),
            vec![(0xf4330c2779dce6be, 0xb5194597ee6a3c56)]
        );
        assert_eq!(
            skels(&fps, "w2"),
            vec![(0x47a5448c1fad9dbe, 0xd512d4e069735710)]
        );
    }
    #[cfg(feature = "lang-go")]
    {
        let (_, fps) = fp_map(
            "go",
            "raw.go",
            "package p\nfunc a() string { s := \"hello\"; return s }\nfunc b() string { s := `hello`; return s }\n",
        );
        assert_eq!(
            skels(&fps, "a").iter().map(|p| p.1).collect::<Vec<_>>(),
            skels(&fps, "b").iter().map(|p| p.1).collect::<Vec<_>>()
        );
    }
    #[cfg(feature = "lang-python")]
    {
        let (facts, fps) = fp_map(
            "python",
            "p.py",
            "def m(x):\n    match x:\n        case 1:\n            y = x + 1\n            return y\n        case _:\n            return 0\n\ndef m2(z):\n    match z:\n        case 1:\n            q = z + 1\n            return q\n        case _:\n            return 0\n",
        );
        assert_eq!(complexity(&facts, "m"), Some(1));
        assert_eq!(skels(&fps, "m").len(), 4);
        assert_eq!(skels(&fps, "m"), skels(&fps, "m2"));
    }
    #[cfg(feature = "lang-typescript")]
    {
        let (facts, fps) = fp_map(
            "javascript",
            "j.js",
            "function s(a) {\n  switch (a) {\n    case 1:\n      return a + 1;\n    default:\n      console.log(a);\n      return 0;\n  }\n}\nfunction s2(b) {\n  switch (b) {\n    case 1:\n      return b + 1;\n    default:\n      console.log(b);\n      return 0;\n  }\n}\n",
        );
        assert_eq!(complexity(&facts, "s"), Some(1));
        assert_eq!(skels(&fps, "s").len(), 3);
        assert_eq!(
            skels(&fps, "s").iter().map(|p| p.1).collect::<Vec<_>>(),
            skels(&fps, "s2").iter().map(|p| p.1).collect::<Vec<_>>()
        );
    }
    #[cfg(feature = "lang-ruby")]
    {
        let (facts, fps) = fp_map(
            "ruby",
            "r.rb",
            "def rb(items)\n  items.each do |i|\n    puts i\n    puts i + 1\n  end\n  [1].map { |v| v + 1 }\nend\n",
        );
        assert_eq!(complexity(&facts, "rb"), None);
        assert_eq!(skels(&fps, "rb").len(), 2);
    }
    #[cfg(feature = "lang-cpp")]
    {
        let (facts, fps) = fp_map(
            "cpp",
            "a.cpp",
            "int g(int a, int b, int c) {\n  if (a and b or c) { return 1; }\n  return 0;\n}\nnamespace sample { int value = 3; }\nint h(int x) {\n  int local = sample::value + x;\n  if (local > 2 and x < 9) { local = sample::value; }\n  return local;\n}\nint h2(int y) {\n  int other = sample::value + y;\n  if (other > 2 and y < 9) { other = sample::value; }\n  return other;\n}\n",
        );
        assert_eq!(complexity(&facts, "g"), Some(3));
        assert_eq!(complexity(&facts, "h"), Some(2));
        assert_eq!(skels(&fps, "h").len(), 4);
        assert_eq!(skels(&fps, "h"), skels(&fps, "h2"));
    }
}

#[test]
fn rust_simple_and_associated_declarations_keep_compact_classification() {
    let simple = ExtractorHarness::for_lang("rust")
        .at_path("simple.rs")
        .extract("fn simple() {}");
    assert!(simple
        .nodes
        .iter()
        .find(|node| node.name == "simple")
        .unwrap()
        .details
        .is_null());
    let methods = ExtractorHarness::for_lang("rust")
        .at_path("simple_method.rs")
        .extract("struct Simple;\nimpl Simple {\n    fn method() {}\n}\n");
    assert_eq!(
        methods
            .nodes
            .iter()
            .find(|node| node.name == "method")
            .unwrap()
            .details["is_static"],
        true
    );
    let same_line = ExtractorHarness::for_lang("rust")
        .at_path("same_line.rs")
        .extract("fn first() {} fn second() {}");
    assert!(same_line
        .nodes
        .iter()
        .filter(|node| matches!(node.name.as_str(), "first" | "second"))
        .all(|node| node.details["column"].as_u64().is_some()));
}

struct ScopeOrderProfile(std::sync::Mutex<Vec<String>>);
impl acdd_code::languages::LanguageProfile for ScopeOrderProfile {
    fn id(&self) -> &'static str {
        "python"
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["py"]
    }
    fn grammar(&self, path: &str) -> tree_sitter::Language {
        acdd_code::languages::require("python")
            .unwrap()
            .grammar(path)
    }
    fn symbol_kind(&self, kind: &str) -> Option<&'static str> {
        (kind == "function_definition").then_some("function")
    }
    fn node_prefix(&self, _kind: &str) -> &'static str {
        "scope-order"
    }
    fn normalize_import(
        &self,
        _owner: &str,
        _module: &str,
    ) -> Option<acdd_code::languages::ImportPath> {
        None
    }
    fn value_flow(&self, node: tree_sitter::Node<'_>, source: &str) -> ValueFlowFacts {
        if node.kind() == "function_definition" {
            let name = node
                .child_by_field_name("name")
                .unwrap()
                .utf8_text(source.as_bytes())
                .unwrap();
            self.0.lock().unwrap().push(format!("flow:{name}"));
        }
        ValueFlowFacts::default()
    }
    fn scope_analysis<'source, 'tree>(
        &self,
        node: tree_sitter::Node<'tree>,
        source: &'source str,
        file: &acdd_code::languages::context::FileContext,
    ) -> Option<ast::scope_analysis::ScopeAnalysis<'source, 'tree>>
    where
        'source: 'tree,
    {
        acdd_code::languages::require("python")
            .unwrap()
            .scope_analysis(node, source, file)
    }
    fn extract_calls(
        &self,
        ctx: &acdd_code::languages::SyntaxContext<'_, '_>,
        _facts: &mut acdd_code::models::Facts,
    ) {
        if ctx.node.kind() == "call" {
            self.0.lock().unwrap().push(format!(
                "call:{}",
                ctx.node.utf8_text(ctx.source.as_bytes()).unwrap()
            ));
        }
    }
    fn extract_file(
        &self,
        path: &str,
        source: &str,
        module: &str,
        facts: &mut acdd_code::models::Facts,
    ) -> anyhow::Result<()> {
        acdd_code::ast::parse::parse_file(self, path, source, module, facts)
    }
}

#[test]
fn incremental_scope_analysis_does_not_invoke_legacy_flow_hooks() {
    let profile = ScopeOrderProfile(std::sync::Mutex::new(Vec::new()));
    let mut facts = acdd_code::models::Facts::default();
    acdd_code::ast::parse::parse_file(
        &profile,
        "probe.py",
        "def outer():\n    first()\n    def inner():\n        nested()\n    last()\n",
        "probe",
        &mut facts,
    )
    .unwrap();
    let trace = profile.0.into_inner().unwrap();
    let expected = ["call:first()", "call:nested()", "call:last()"];
    assert_eq!(trace, expected);
}

struct DeclarativeProfile(&'static SyntaxGrammarSpec);
impl LanguageProfile for DeclarativeProfile {
    fn id(&self) -> &'static str {
        "python"
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["py"]
    }
    fn grammar(&self, path: &str) -> tree_sitter::Language {
        languages::require("python").unwrap().grammar(path)
    }
    fn symbol_kind(&self, _kind: &str) -> Option<&'static str> {
        None
    }
    fn syntax_grammar_spec(&self) -> Option<&'static SyntaxGrammarSpec> {
        Some(self.0)
    }
    fn node_prefix(&self, _kind: &str) -> &'static str {
        "declarative"
    }
    fn normalize_import(&self, _owner: &str, _module: &str) -> Option<languages::ImportPath> {
        None
    }
    fn extract_file(
        &self,
        path: &str,
        source: &str,
        module: &str,
        facts: &mut acdd_code::models::Facts,
    ) -> anyhow::Result<()> {
        acdd_code::ast::parse::parse_file(self, path, source, module, facts)
    }
}
static SYNTAX_BINDINGS: acdd_code::languages::BindingGrammarSpec =
    acdd_code::languages::BindingGrammarSpec {
        rules: &[
            ("identifier", acdd_code::languages::BindingRule::Ident),
            ("parameters", acdd_code::languages::BindingRule::Container),
        ],
        lhs: &[(
            "assignment",
            acdd_code::languages::BindingLhsRule::Field("left"),
        )],
        ..acdd_code::languages::BindingGrammarSpec::DEFAULT
    };
static SYNTAX: SyntaxGrammarSpec = SyntaxGrammarSpec {
    declarations: &[("function_definition", "function")],
    references: &["call"],
    scopes: &["module", "function_definition"],
    imports: &["import_statement"],
    member_access: &["attribute"],
    comments: &["comment"],
    bindings: Some(&SYNTAX_BINDINGS),
    ..SyntaxGrammarSpec::DEFAULT
};
static INVALID: [SyntaxGrammarSpec; 6] = [
    SyntaxGrammarSpec {
        declarations: &[("unknown_decl", "function")],
        ..SyntaxGrammarSpec::DEFAULT
    },
    SyntaxGrammarSpec {
        references: &["unknown_ref"],
        ..SyntaxGrammarSpec::DEFAULT
    },
    SyntaxGrammarSpec {
        scopes: &["unknown_scope"],
        ..SyntaxGrammarSpec::DEFAULT
    },
    SyntaxGrammarSpec {
        imports: &["unknown_import"],
        ..SyntaxGrammarSpec::DEFAULT
    },
    SyntaxGrammarSpec {
        member_access: &["unknown_member"],
        ..SyntaxGrammarSpec::DEFAULT
    },
    SyntaxGrammarSpec {
        comments: &["unknown_comment"],
        ..SyntaxGrammarSpec::DEFAULT
    },
];

const SYNTAX_SOURCE: &str =
    "import package\n# profile-doc\ndef sample(arg):\n    local = arg\n    service.execute()\n";

#[test]
fn declarative_syntax_categories_validate_and_emit_facts() {
    let mut syntax_facts = acdd_code::models::Facts::default();
    acdd_code::ast::parse::parse_file(
        &DeclarativeProfile(&SYNTAX),
        "syntax.py",
        SYNTAX_SOURCE,
        "syntax",
        &mut syntax_facts,
    )
    .unwrap();
    let declaration = syntax_facts.nodes.iter().find(|node| node.name == "sample");
    for (category, observed) in [
        (
            "declaration",
            declaration
                .is_some_and(|node| node.kind == acdd_code::models::tags::NodeKind::Function),
        ),
        (
            "scope",
            declaration.is_some_and(|node| {
                crate::common::assertions::projected_node_details(&syntax_facts, node)["bindings"]
                    == json!(["arg", "local"])
            }),
        ),
        (
            "comment",
            declaration.is_some_and(|node| node.details["doc"] == "# profile-doc"),
        ),
        (
            "reference",
            syntax_facts.references.iter().any(|reference| {
                reference.kind == "calls" && reference.expression == "service.execute"
            }),
        ),
        (
            "import",
            syntax_facts.references.iter().any(|reference| {
                reference.kind == "imports" && reference.expression == "import package"
            }),
        ),
        (
            "member",
            syntax_facts.references.iter().any(|reference| {
                reference.kind == "reads" && reference.expression == "service.execute"
            }),
        ),
    ] {
        assert!(observed, "SyntaxGrammarSpec {category}: {syntax_facts:?}");
    }
    for spec in &INVALID {
        let mut facts = acdd_code::models::Facts::default();
        let error = acdd_code::ast::parse::parse_file(
            &DeclarativeProfile(spec),
            "invalid.py",
            SYNTAX_SOURCE,
            "invalid",
            &mut facts,
        )
        .unwrap_err();
        assert!(error.to_string().contains("unknown named kind"), "{error}");
        assert!(facts.nodes.is_empty());
        assert!(facts.references.is_empty());
    }
}

#[test]
fn nested_body_bindings_stay_in_their_own_callable_frames() {
    for (language, path, source) in [
        (
            "python",
            "nested.py",
            "def outer():\n    outer_only = object()\n    def inner():\n        inner_only = object()\n        return inner_only\n    callback = lambda: object()\n    return outer_only\n",
        ),
        (
            "rust",
            "nested.rs",
            "fn outer() { let outer_only = Thing::new(); fn inner() { let inner_only = Thing::new(); } let callback = || { let closure_only = Thing::new(); }; }",
        ),
        (
            "typescript",
            "nested.ts",
            "function outer() { const outer_only = new Thing(); function inner() { const inner_only = new Thing(); return inner_only; } const callback = () => { const closure_only = new Thing(); }; return outer_only; }",
        ),
    ] {
        let facts = ExtractorHarness::for_lang(language).at_path(path).extract(source);

        assert!(facts.errors.is_empty(), "{language}: {:?}", facts.errors);
        let flow = |name| {
            let owner = facts.nodes.iter().find(|node| node.name == name).unwrap();
            let details = crate::common::assertions::projected_node_details(&facts, owner);
            serde_json::from_value::<ValueFlowFacts>(details["value_flow"].clone()).unwrap()
        };
        let outer = flow("outer");
        assert!(outer.bindings.iter().any(|binding| binding.name == "outer_only"));
        assert!(
            !outer
                .bindings
                .iter()
                .any(|binding| matches!(binding.name.as_str(), "inner_only" | "closure_only"))
        );
        let inner = flow("inner");
        assert!(inner.bindings.iter().any(|binding| binding.name == "inner_only"));
        assert!(!inner.bindings.iter().any(|binding| binding.name == "outer_only"));
    }
}
