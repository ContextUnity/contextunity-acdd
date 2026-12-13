#[path = "common/mod.rs"]
#[allow(dead_code)]
mod common;

#[path = "languages/mod.rs"]
mod languages;
pub(crate) use languages::support;

#[path = "framework_manifests/mod.rs"]
mod manifests;

#[test]
fn helper_modules_are_not_advertised_as_language_profiles() {
    use acdd_index::languages;

    for (id, feature) in [
        ("support", "lang-support"),
        ("registries", "lang-registries"),
    ] {
        assert!(
            !languages::AVAILABLE_LANGUAGE_FEATURES.contains(&feature),
            "helper module {id} was advertised as an available language feature"
        );
        let error = match languages::require(id) {
            Ok(profile) => panic!(
                "helper module {id} unexpectedly resolved to profile {}",
                profile.id()
            ),
            Err(error) => error.to_string(),
        };
        assert!(
            error.starts_with("unknown AST language"),
            "helper module {id} should be reported as unknown, got: {error}"
        );
    }
}

#[cfg(all(feature = "lang-python", feature = "lang-typescript"))]
mod cognitive_and_statement_contracts {
    use acdd_index::ast;
    use acdd_index::models::details::NodeDetailKey;

    #[test]
    fn python_and_typescript_emit_single_pass_complexity_and_statement_fingerprints() {
        let py_src = "def check(items):\n    for x in items:\n        if x > 0:\n            return x\n    return 0\n";
        let py_facts = ast::extract("app.py", "python", py_src).unwrap();
        let py_fn = py_facts.nodes.iter().find(|n| n.name == "check").unwrap();
        assert_eq!(
            py_fn.details[NodeDetailKey::COGNITIVE_COMPLEXITY].as_u64(),
            Some(3)
        );
        assert_eq!(
            py_fn.details[NodeDetailKey::MAX_NESTING_DEPTH].as_u64(),
            Some(2)
        );
        assert!(!py_facts.statement_fingerprints.is_empty());

        let ts_src = "export function route(kind: string): number {\n  switch (kind) {\n    case 'a': return 1;\n    case 'b': return 2;\n    default: return 0;\n  }\n}\n\nexport function withCallback(items: number[], ready: boolean): number {\n  const mapped = items.map((x: number): number => {\n    if (x > 0) {\n      return x;\n    }\n    return 0;\n  });\n  if (ready) {\n    return mapped.length;\n  }\n  return 0;\n}\n";
        let ts_facts = ast::extract("app.ts", "typescript", ts_src).unwrap();
        let ts_fn = ts_facts.nodes.iter().find(|n| n.name == "route").unwrap();
        assert_eq!(
            ts_fn.details[NodeDetailKey::COGNITIVE_COMPLEXITY].as_u64(),
            Some(1)
        );
        assert_eq!(
            ts_fn.details[NodeDetailKey::MAX_NESTING_DEPTH].as_u64(),
            Some(1)
        );
        let outer_cb = ts_facts
            .nodes
            .iter()
            .find(|n| n.name == "withCallback")
            .unwrap();
        assert_eq!(
            outer_cb.details[NodeDetailKey::COGNITIVE_COMPLEXITY].as_u64(),
            Some(1)
        );
        assert_eq!(
            outer_cb.details[NodeDetailKey::MAX_NESTING_DEPTH].as_u64(),
            Some(1)
        );
        let inner_cb = ts_facts
            .nodes
            .iter()
            .find(|n| n.name.starts_with("anonymous@"))
            .unwrap();
        assert_eq!(
            inner_cb.details[NodeDetailKey::COGNITIVE_COMPLEXITY].as_u64(),
            Some(1)
        );
        assert_eq!(
            inner_cb.details[NodeDetailKey::MAX_NESTING_DEPTH].as_u64(),
            Some(1)
        );
    }
}

#[cfg(all(
    feature = "lang-python",
    feature = "lang-rust",
    feature = "lang-typescript",
    feature = "lang-bash"
))]
#[test]
fn string_test_facts_extract_decode_and_round_trip_per_profile() {
    use acdd_index::models::string_test_facts::{StringTestForm, StringTestForm::*, StringTests};
    use acdd_index::typed_facts::binary::{BinaryDecode, BinaryEncode};
    use acdd_index::typed_facts::TypedFacts;

    type Row = (
        &'static str,
        &'static str,
        String,
        Vec<(StringTestForm, String)>,
    );
    let owned = |tests: &[(StringTestForm, &str)]| {
        tests
            .iter()
            .map(|(f, l)| (*f, (*l).to_owned()))
            .collect::<Vec<_>>()
    };
    let many: String = (0..40)
        .map(|i| format!("    if p == \"v{i}\":\n        return {i}\n"))
        .collect();
    let rows: Vec<Row> = vec![
        ("a.rs", "rust", r#"fn classify(p: &str, k: &str) -> u8 {
    if p.starts_with("src/") || p.ends_with("\n") || p.contains(r"a\b") || p == "x" || p != "y" { return 1; }
    if p.starts_with(k) || k == p || p.contains('c') || p == "" { return 2; }
    if p.as_bytes() == b"\xff" || p.as_bytes() == b"ok" || p.eq("\u{e9}\x41") { return 3; }
    match p { "m" => 4, _ => 0 }
}
"#.to_owned(), owned(&[(Prefix, "src/"), (Suffix, "\n"), (Contains, "a\\b"), (Equals, "x"), (Equals, "y"), (Equals, "ok"), (Equals, "éA"), (Equals, "m")])),
        ("a.py", "python", r#"def classify(p, k):
    if p.startswith("src/") or p.endswith('\t') or "gen" in p or p == "x" or p not in "yz":
        return 1
    if p.startswith(k) or p == f"{k}!" or p.startswith(f"plain") or p == r"\n" or p == "":
        return 2
    if p == b"\xff" or p == b"ok" or p == "é\x41":
        return 3
    match p:
        case "m":
            return 4
    return 0
"#.to_owned(), owned(&[(Prefix, "src/"), (Suffix, "\t"), (Contains, "gen"), (Equals, "x"), (Contains, "yz"), (Prefix, "plain"), (Equals, "\\n"), (Equals, "ok"), (Equals, "éA")])),
        ("a.ts", "typescript", r#"export function classify(p: string, k: string): number {
  if (p.startsWith("src/") || p.endsWith('.ts') || p.includes(`tpl`)) return 1;
  if (p === "x" || p !== 'y' || p == "\u{e9}\x41" || p.includes(`a${k}`) || k === p) return 2;
  switch (p) { case "m": return 3; default: return 0; }
}
"#.to_owned(), owned(&[(Prefix, "src/"), (Suffix, ".ts"), (Contains, "tpl"), (Equals, "x"), (Equals, "y"), (Equals, "éA"), (Equals, "m")])),
        ("esc.rs", "rust", r##"fn classify(p: &str) -> u8 {
    if p == "\u{1F600}" || p == "a\
        b" || p.as_bytes() == br#"raw\n"# || p.as_bytes() == b"\xc3\xa9" { return 1; }
    if p.starts_with(/* lead */ "c/") { return 2; }
    0
}
"##.to_owned(), owned(&[(Equals, "\u{1F600}"), (Equals, "ab"), (Equals, "raw\\n"), (Equals, "é"), (Prefix, "c/")])),
        ("esc.py", "python", r#"def classify(p, q):
    if p == b"\377" or p == b"\303\251" or p == "\b\f\v\101" or p == "a\
    b":
        return 1
    if p.startswith(  # lead
            "c/"):
        return 2
    if "a" < p == q or p == "one" == q == "two" or p == "x" == "y":
        return 3
    if p == "m1" in q or p in "m2" == q:
        return 4
    if p == "\a" or p == "\\a" or p == "\uD83D\uDE00" or p == b"\u0041" or p == "\x+1" or p == "\u{+41}":
        return 5
    return 0
"#.to_owned(), owned(&[(Equals, "é"), (Equals, "\u{8}\u{c}\u{b}A"), (Equals, "a    b"), (Prefix, "c/"), (Equals, "one"), (Equals, "two"), (Equals, "x"), (Equals, "y"), (Equals, "m1"), (Contains, "m1"), (Contains, "m2"), (Equals, "m2"), (Equals, "\u{7}"), (Equals, "\\a"), (Equals, "\\u0041")])),
        ("esc.ts", "typescript", r#"export function classify(p: string): number {
  if (p === "\uD83D\uDE00" || p === "\b\f\v" || p === "\uDE00" || p.startsWith(/* lead */ "c/")) return 1;
  if (p === "\q" || p === "q" || p === "\a") return 2;
  return 0;
}
"#.to_owned(), owned(&[(Equals, "\u{1F600}"), (Equals, "\u{8}\u{c}\u{b}"), (Prefix, "c/"), (Equals, "q"), (Equals, "q"), (Equals, "a")])),
        ("a.sh", "bash","classify() {\n  [ \"$1\" = \"x\" ]\n}\n".to_owned(), Vec::new()),
        ("many.py", "python", format!("def classify(p):\n{many}    return 0\n"), (0..32).map(|i| (Equals, format!("v{i}"))).collect()),
    ];
    for (path, language, source, expected) in rows {
        let typed = acdd_index::ast::extract_typed(path, language, &source).unwrap();
        let mut untabled = Vec::new();
        typed.encode(&mut untabled);
        let mut tabled = Vec::new();
        typed.encode_with_string_table(&mut tabled);
        let decoded = [
            TypedFacts::decode(&untabled, &mut 0).unwrap(),
            TypedFacts::decode_with_string_table(&tabled, &mut 0).unwrap(),
        ];
        let tests_of = |facts: &TypedFacts| -> Option<StringTests> {
            let node = facts.facts.nodes.iter().find(|n| n.name == "classify")?;
            node.native_semantic.as_ref()?.string_tests.clone()
        };
        let extracted = tests_of(&typed);
        let actual: Vec<_> = extracted
            .iter()
            .flat_map(|t| t.tests.iter().map(|t| (t.form, t.literal.clone())))
            .collect();
        assert_eq!(actual, expected, "{language} string tests");
        assert_eq!(
            extracted.as_ref().map(|t| t.count),
            (!expected.is_empty()).then(|| if path == "many.py" {
                40
            } else {
                expected.len()
            }),
            "{path} exact count"
        );
        for round_trip in &decoded {
            assert_eq!(
                tests_of(round_trip),
                extracted,
                "{path} binary codec round trip"
            );
        }
        let node = typed
            .facts
            .nodes
            .iter()
            .find(|n| n.name == "classify")
            .unwrap();
        let projected = serde_json::to_value(node).unwrap()["details"]["string_tests"].clone();
        assert_eq!(
            projected,
            serde_json::to_value(&extracted).unwrap(),
            "{path} boundary projection"
        );
    }
}

#[cfg(feature = "lang-python")]
#[test]
fn django_call_to_file_semantic_pack_replacement_contract() {
    use acdd_index::ast::extract_typed_with_registry;
    use acdd_index::languages::dependency_registry::DependencyRegistry;

    let temporary =
        acdd_core::fs::ScopedTempDir::create("acdd-framework-packs-call-to-file").unwrap();
    let semantic_root = temporary.path().join("semantic-replacement");
    std::fs::create_dir_all(semantic_root.join(".acdd/frameworks")).unwrap();
    std::fs::write(
        semantic_root.join("pyproject.toml"),
        "[project]\nname='call-file-fixture'\ndependencies=['django']\n",
    )
    .unwrap();
    let replacement = semantic_root.join(".acdd/frameworks/django.toml");
    for (phase, enabled) in [
        ("bundled", true),
        ("empty replacement", false),
        ("restored", true),
    ] {
        if phase == "empty replacement" {
            std::fs::write(&replacement, "replace = true\n").unwrap();
        } else if phase == "restored" {
            std::fs::remove_file(&replacement).unwrap();
        }
        let registry =
            DependencyRegistry::try_collect_with_paths(&semantic_root, None, &[]).unwrap();
        let extracted = extract_typed_with_registry(
            "views.py",
            "python",
            "from django.shortcuts import render as show_page\n\ndef page(request):\n    return show_page(request, 'catalog/card.html')\n\ndef shadowed(request, show_page):\n    return show_page(request, 'catalog/card.html')\n\ndef starred(request, args):\n    return show_page(*args, 'catalog/card.html')\n\ndef comprehension(request, callbacks):\n    return [show_page(request, 'catalog/card.html') for show_page in callbacks]\n",
            &registry,
        )
        .unwrap();
        assert!(extracted.facts.errors.is_empty(), "{phase}: parse errors");
        let native_owner = &extracted
            .facts
            .nodes
            .iter()
            .find(|node| node.name == "page")
            .expect("native ordinary caller declaration survives replacement")
            .id;
        let native_consumers: Vec<_> = extracted
            .facts
            .semantic
            .entries()
            .flat_map(|(_, entry)| match &entry.state {
                acdd_index::typed_facts::SemanticState::Valid { facts, .. } => facts.iter(),
                acdd_index::typed_facts::SemanticState::Invalid { .. } => {
                    panic!("{phase}: canonical native semantic facts must remain valid")
                }
            })
            .filter(|fact| {
                matches!(
                    fact.role,
                    acdd_index::semantic::SemanticFactRole::CallToFile { .. }
                )
            })
            .collect();
        assert_eq!(
            native_consumers.len(),
            usize::from(enabled),
            "{phase}: native exact imported-call consumer fact"
        );
        assert!(
            native_consumers
                .iter()
                .all(|fact| &fact.occurrence.owner_id == native_owner),
            "{phase}: native actual caller declaration"
        );
        let extracted = serde_json::to_value(&extracted).unwrap();
        let nodes = extracted["nodes"].as_array().unwrap();
        let owner = nodes
            .iter()
            .find(|node| node["name"] == "page")
            .expect("ordinary caller declaration survives replacement");
        let consumers: Vec<_> = nodes
            .iter()
            .flat_map(|node| {
                node["details"]
                    .get("semantic_facts")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
            })
            .filter(|fact| fact["role"]["kind"] == "call_to_file")
            .collect();
        if enabled {
            assert_eq!(
                consumers.len(),
                1,
                "{phase}: exact imported-call consumer fact"
            );
            assert_eq!(
                consumers[0]["occurrence"]["owner_id"], owner["id"],
                "{phase}: actual caller declaration"
            );
            assert_eq!(
                consumers[0]["role"],
                serde_json::json!({"kind":"call_to_file","import_owner":"module:views.py","alias":"show_page","module":"django.shortcuts","export":"render","relation":"renders_template"})
            );
            assert_eq!(
                consumers[0]["identity"]["path"], "catalog/card.html",
                "{phase}: literal identity"
            );
            assert_eq!(
                consumers[0]["identity"]["target"],
                serde_json::json!({"kind":"project_path_suffix","prefix":"templates/","language":"html"})
            );
            assert_eq!(consumers[0]["occurrence"]["line"], 4, "{phase}: occurrence");
            for field in ["", "/identity", "/occurrence", "/role"] {
                let mut malformed = consumers[0].clone();
                malformed
                    .pointer_mut(field)
                    .unwrap()
                    .as_object_mut()
                    .unwrap()
                    .insert("unsupported".into(), true.into());
                assert!(
                    serde_json::from_value::<acdd_index::semantic::SemanticFact>(malformed)
                        .is_err(),
                    "strict stored DTO field {field}"
                );
            }
        } else {
            assert!(
                consumers.is_empty(),
                "empty replacement must remove consumer facts: {consumers:?}"
            );
        }
    }
}
