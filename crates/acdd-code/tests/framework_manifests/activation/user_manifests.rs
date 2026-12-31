use super::*;

#[cfg(feature = "lang-html")]
#[test]
fn framework_manifest_accepts_generic_typed_rules_and_formats() {
    let mut failures = Vec::new();
    for (name, extension, source) in [
        (
            "django",
            "toml",
            include_str!("../../../../../crates/acdd-code/src/languages/manifests/python/django.toml"),
        ),
        (
            "starlette",
            "toml",
            include_str!("../../../../../crates/acdd-code/src/languages/manifests/python/starlette.toml"),
        ),
        (
            "fastapi",
            "toml",
            include_str!("../../../../../crates/acdd-code/src/languages/manifests/python/fastapi.toml"),
        ),
        (
            "nuxt",
            "toml",
            include_str!("../../../../../crates/acdd-code/src/languages/manifests/typescript/nuxt.toml"),
        ),
        (
            "vue-runtime",
            "toml",
            include_str!(
                "../../../../../crates/acdd-code/src/languages/manifests/typescript/vue-runtime.toml"
            ),
        ),
        (
            "htmx",
            "toml",
            include_str!("../../../../../crates/acdd-code/src/languages/manifests/web/htmx.toml"),
        ),
        (
            "alpinejs",
            "toml",
            include_str!("../../../../../crates/acdd-code/src/languages/manifests/web/alpinejs.toml"),
        ),
        (
            "gridviewspec",
            "toml",
            include_str!(
                "../../../../../crates/acdd-code/src/languages/manifests/python/gridviewspec.toml"
            ),
        ),
        (
            "rmcp",
            "toml",
            include_str!("../../../../../crates/acdd-code/src/languages/manifests/rust/rmcp.toml"),
        ),
        (
            "axum",
            "toml",
            include_str!("../../../../../crates/acdd-code/src/languages/manifests/rust/axum.toml"),
        ),
        (
            "actix",
            "toml",
            include_str!("../../../../../crates/acdd-code/src/languages/manifests/rust/actix.toml"),
        ),
        (
            "declarative-rules",
            "toml",
            include_str!(
                "../../../../../skills/acdd/references/frameworks/declarative-rules.toml.example"
            ),
        ),
        (
            "declarative-rules",
            "yaml",
            include_str!(
                "../../../../../skills/acdd/references/frameworks/declarative-rules.yaml.example"
            ),
        ),
    ] {
        let identity = if name == "declarative-rules" {
            "project-rules"
        } else {
            name
        };
        let manifest = format!(".acdd/frameworks/{identity}.{extension}");
        let result = FrameworkHarness::from_manifests(&[(&manifest, source)]).and_then(|harness| {
            harness.link_sources(&[("index.html", "html", "<p>Example manifest</p>")])
        });
        if let Err(error) = result {
            failures.push(format!(
                "{name}.{extension} ({manifest}) failed production loading: {error:#}"
            ));
        }
    }
    for (language, operation) in [
        (
            "python",
            serde_json::json!({"kind":"named_binding","domain":"paint","binding":{"kind":"call_reference","callee":{"kind":"imported","module":"tablekit","export":"Column"},"key":{"kind":"keyword","name":"renderer"},"provider_scopes":[{"workspace":"","project":"../frontend","package":"runtime"}]}}),
        ),
        (
            "python",
            serde_json::json!({"kind":"named_binding","domain":"paint","binding":{"kind":"call_reference","callee":{"kind":"imported","module":"tablekit","export":"Column"},"key":{"kind":"keyword","name":"renderer"},"provider_scopes":[{"workspace":"unknown","project":"frontend","package":"runtime"}]}}),
        ),
        (
            "python",
            serde_json::json!({"kind":"named_binding","domain":"filters","binding":{"kind":"assignment_definition","receiver_type":{"module":"jinja2","export":"Environment","extra":true},"member":"filters","template_root":"templates"}}),
        ),
        (
            "python",
            serde_json::json!({"kind":"named_binding","domain":"filters","binding":{"kind":"assignment_definition","receiver_type":{"module":"jinja2","export":"Environment"},"member":"filters","template_root":"../templates"}}),
        ),
        (
            "html",
            serde_json::json!({"kind":"named_binding","domain":"filters","binding":{"kind":"template_reference","symbol_kind":"tag"}}),
        ),
        (
            "python",
            serde_json::json!({"kind":"http_client_call","callee":"fetch","receivers":[],"methods":{},"default_method":"GET","url_key":"url","method_key":"method","relative_prefixes":["/"],"target_context":{"request_owners":[],"route_owners":["app.py"]}}),
        ),
        (
            "python",
            serde_json::json!({"kind":"http_client_call","callee":"fetch","receivers":[],"methods":{},"default_method":"GET","url_key":"url","method_key":"method","relative_prefixes":["/"],"target_context":{"request_owners":["test.py"],"route_owners":["../app.py"]}}),
        ),
        (
            "python",
            serde_json::json!({"kind":"http_client_call","callee":"fetch","receivers":[],"methods":{},"default_method":"GET","url_key":"url","method_key":"method","relative_prefixes":["/"],"target_context":{"request_owners":["test.py"],"route_owners":["app.py","app.py"]}}),
        ),
    ] {
        let pack = serde_json::json!({"syntax_rules":[{"id":"strict","language":language,"operation":operation}]});
        let mut sources =
            VirtualWorkspace::from_files(&[("index.html", "<p>Strict residual schema</p>")]);
        sources.write(
            ".acdd/frameworks/strict.toml",
            &toml::to_string(&pack).unwrap(),
        );
        if sources.index().is_ok() {
            failures.push(format!(
                "malformed residual descriptor accepted by the in-memory production linker: {pack}"
            ));
        }
    }
    let complete_toml = r#"replace = true
[[syntax_rules]]
id = "template-symbols"
language = "html"
activation = [{ kind = "package", name = "django" }]
operation = { kind = "template_symbols", requires_loader = false, tags = ["csrf_token"], filters = ["safe"], libraries = [], library_routes = { static = "static" } }
"#;
    let complete_yaml = r#"replace: true
syntax_rules:
  - id: template-symbols
    language: html
    activation:
      - kind: package
        name: django
    operation:
      kind: template_symbols
      requires_loader: false
      tags: [csrf_token]
      filters: [safe]
      libraries: []
      library_routes:
        static: static
"#;

    for (extension, complete_manifest) in [
        ("toml", complete_toml),
        ("yaml", complete_yaml),
        ("yml", complete_yaml),
    ] {
        let mut sources = VirtualWorkspace::from_files(&[
            (
                "pyproject.toml",
                "[project]\nname = 'sample'\ndependencies = ['django>=5']\n",
            ),
            ("index.html", "{% csrf_token %}{{ value|safe }}\n"),
        ]);
        sources.write(
            format!(".acdd/frameworks/django.{extension}"),
            complete_manifest,
        );
        let indexed = match sources.index() {
            Ok(indexed) => indexed,
            Err(error) => {
                failures.push(format!(
                    "valid .{extension} generic manifest failed to build: {error:#}"
                ));
                continue;
            }
        };
        let indexed_file = query_count(
            &indexed.conn,
            "SELECT count(*) FROM path_dictionary WHERE path=?1",
            ["index.html"],
        );
        if indexed_file != 1 {
            failures.push(format!(
                "generic .{extension} manifest published {indexed_file} index rows"
            ));
        }
    }

    for extension in ["toml", "yaml", "yml"] {
        for legacy_section in ["receivers", "builtins", "filters", "routes"] {
            let manifest = if extension == "toml" {
                format!("{legacy_section} = []\n")
            } else {
                format!("{legacy_section}: []\n")
            };
            let manifest_path = format!(".acdd/frameworks/django.{extension}");
            if FrameworkHarness::from_manifests(&[(manifest_path.as_str(), manifest.as_str())])
                .is_ok()
            {
                failures.push(format!(
                    ".{extension} legacy section {legacy_section} was accepted by the production manifest parser"
                ));
            }
        }
    }

    let empty =
        FrameworkHarness::from_manifests(&[(".acdd/frameworks/django.toml", "enabled = false\n")])
            .and_then(|harness| {
                harness.link_sources(&[(
                    "index.html",
                    "html",
                    "<p>Empty typed rule manifest</p>\n",
                )])
            });
    if let Err(error) = empty {
        failures.push(format!("empty disabled manifest was rejected: {error:#}"));
    }

    let undeclared =
        FrameworkHarness::from_manifests(&[(".acdd/frameworks/django.toml", complete_toml)])
            .unwrap();
    undeclared
        .link_sources(&[("index.html", "html", "<p>No framework declaration</p>\n")])
        .unwrap();
    assert_eq!(
        failures,
        Vec::<String>::new(),
        "manifest contract failures:\n{}",
        failures.join("\n")
    );
}
#[cfg(feature = "lang-html")]
#[test]
fn invalid_user_framework_manifest_fails_before_index_publication() {
    let complete = "";
    let mut failures = Vec::new();
    let invalid_manifests = [
        ("nonboolean enabled", "toml", format!("enabled = 'false'\n{complete}")),
        ("nonboolean enabled", "yaml", "enabled: 'false'\n".to_owned()),
        ("nonboolean enabled", "yml", "enabled: 0\n".to_owned()),
        ("removed legacy section", "toml", "receivers = []\n".to_owned()),
        ("removed legacy section", "yaml", "builtins: []\n".to_owned()),
        ("wrong syntax rule shape", "toml", "syntax_rules = {}\n".to_owned()),
        ("conflicting modes", "toml", "extend = true\nreplace = true\n".to_owned()),
        ("wrong mode shape", "toml", "extend = 'true'\n".to_owned()),
        ("malformed TOML syntax", "toml", "syntax_rules = [\n".to_owned()),
        (
            "duplicate table headers",
            "toml",
            format!("{complete}[unused]\nfirst = 1\n[unused]\nsecond = 2\n"),
        ),
        (
            "duplicate keys",
            "toml",
            format!("{complete}[unused]\nfirst = 1\nfirst = 2\n"),
        ),
        (
            "removed legacy section redeclared as a table",
            "toml",
            format!("{complete}[receivers]\nname = 'duplicate-shape'\n"),
        ),
        (
            "nested table before dotted key",
            "toml",
            format!(
                "{complete}[unused.receivers]\nname = 'declared-as-table'\n[unused]\nreceivers = []\n"
            ),
        ),
        (
            "dotted key before nested table",
            "toml",
            format!(
                "{complete}[unused]\nreceivers = []\n[unused.receivers]\nname = 'declared-as-table'\n"
            ),
        ),
        (
            "malformed YAML syntax",
            "yaml",
            "syntax_rules: [\n".to_owned(),
        ),
        (
            "malformed YAML syntax",
            "yml",
            "syntax_rules: [\n".to_owned(),
        ),
    ];
    let project_files = [
        (
            "pyproject.toml",
            "[project]\nname = 'sample'\ndependencies = ['django>=5']\n",
        ),
        (
            "shop/views.py",
            "from django.shortcuts import render\ndef page(request):\n    return render(request, 'templates/page.html', {'title': 'Welcome'})\n",
        ),
        ("shop/templates/page.html", "<h1>{{ title }}</h1>\n"),
    ];

    let workspace = FrameworkHarness::persisted(&project_files);
    for (invalid_kind, extension, manifest) in invalid_manifests {
        for prior_extension in ["toml", "yaml", "yml"] {
            let prior = workspace.path(format!(".acdd/frameworks/django.{prior_extension}"));
            if prior.exists() {
                std::fs::remove_file(prior).unwrap();
            }
        }
        let manifest_path = format!(".acdd/frameworks/django.{extension}");
        workspace.write(manifest_path.as_str(), manifest.as_str());
        let result = crate::languages::support::with_build_permit(|| {
            acdd_code::pipeline::build(workspace.root(), &workspace.db(), None)
        });
        if result.is_ok() || workspace.db().exists() {
            failures.push(format!("a declared Django project with {invalid_kind} in its .{extension} manifest was accepted or published index"));
        }
    }
    assert!(
        failures.is_empty(),
        "invalid manifest contract failures:\n{}",
        failures.join("\n")
    );
}

#[test]
fn activation_condition_and_language_context_matrix() {
    use acdd_code::models::facts::FileActivationSignals;
    use languages::manifests::semantic::ActivationCondition;
    use std::collections::BTreeSet;

    let legacy_toml = r#"
[[syntax_rules]]
id = "legacy-package"
language = "html"
package_family = "python"
activation = [{ kind = "package", name = "django" }]
operation = { kind = "template_symbols", requires_loader = false, tags = ["csrf_token"], filters = [], libraries = [], library_routes = {} }
"#;
    let legacy_registry = FrameworkHarness::from_manifests(&[
        ("requirements.txt", "django>=5\n"),
        (".acdd/frameworks/legacy.toml", legacy_toml),
    ])
    .unwrap()
    .registry;
    let legacy_ctx = legacy_registry.language_context_for_path("index.html");
    let legacy_rule = legacy_ctx
        .syntax_rules
        .iter()
        .find(|rule| rule.pack == "legacy" && rule.id.as_str() == "legacy-package")
        .expect("legacy package activation rule must load");
    assert_eq!(
        legacy_rule.activation,
        vec![ActivationCondition::Package {
            name: "django".into()
        }]
    );

    let syntax_pack = r#"
[[syntax_rules]]
id = "syntax-magic"
language = "html"
package_family = "javascript"
activation = [{ kind = "any", conditions = [{ kind = "package", name = "alpinejs" }, { kind = "syntax_attribute", name = "x-data" }, { kind = "syntax_attribute_prefix", prefix = "x-on:" }, { kind = "file_extension", extension = "j2" }] }]
operation = { kind = "template_symbols", requires_loader = false, tags = ["alpha"], filters = [], libraries = [], library_routes = {} }
"#;
    let invalid_cases = [
        (
            "unknown activation kind",
            r#"[[syntax_rules]]
id = "bad"
language = "html"
activation = [{ kind = "header", name = "x" }]
operation = { kind = "template_symbols", requires_loader = false, tags = ["a"], filters = [], libraries = [], library_routes = {} }
"#,
        ),
        (
            "unknown activation field",
            r#"[[syntax_rules]]
id = "bad"
language = "html"
activation = [{ kind = "syntax_attribute", name = "x-data", extra = true }]
operation = { kind = "template_symbols", requires_loader = false, tags = ["a"], filters = [], libraries = [], library_routes = {} }
"#,
        ),
        (
            "empty syntax attribute",
            r#"[[syntax_rules]]
id = "bad"
language = "html"
activation = [{ kind = "syntax_attribute", name = "  " }]
operation = { kind = "template_symbols", requires_loader = false, tags = ["a"], filters = [], libraries = [], library_routes = {} }
"#,
        ),
        (
            "empty syntax prefix",
            r#"[[syntax_rules]]
id = "bad"
language = "html"
activation = [{ kind = "syntax_attribute_prefix", prefix = "" }]
operation = { kind = "template_symbols", requires_loader = false, tags = ["a"], filters = [], libraries = [], library_routes = {} }
"#,
        ),
        (
            "leading dot file extension",
            r#"[[syntax_rules]]
id = "bad"
language = "html"
activation = [{ kind = "file_extension", extension = ".j2" }]
operation = { kind = "template_symbols", requires_loader = false, tags = ["a"], filters = [], libraries = [], library_routes = {} }
"#,
        ),
        (
            "empty any conditions",
            r#"[[syntax_rules]]
id = "bad"
language = "html"
activation = [{ kind = "any", conditions = [] }]
operation = { kind = "template_symbols", requires_loader = false, tags = ["a"], filters = [], libraries = [], library_routes = {} }
"#,
        ),
        (
            "deeply nested any (>4)",
            r#"[[syntax_rules]]
id = "bad"
language = "html"
activation = [{ kind = "any", conditions = [{ kind = "any", conditions = [{ kind = "any", conditions = [{ kind = "any", conditions = [{ kind = "any", conditions = [{ kind = "package", name = "django" }] }] }] }] }] }]
operation = { kind = "template_symbols", requires_loader = false, tags = ["a"], filters = [], libraries = [], library_routes = {} }
"#,
        ),
        (
            "unsupported language id",
            r#"[[syntax_rules]]
id = "bad"
language = "elixir"
operation = { kind = "implicit_builtins", names = ["foo"] }
"#,
        ),
        (
            "unknown package family",
            r#"[[syntax_rules]]
id = "bad"
language = "html"
package_family = "unknown_family"
operation = { kind = "implicit_builtins", names = ["foo"] }
"#,
        ),
    ];
    for (label, source) in invalid_cases {
        assert!(
            FrameworkHarness::from_manifests(&[(".acdd/frameworks/invalid.toml", source)]).is_err(),
            "expected fail-closed rejection for {label}"
        );
    }

    let max_depth_ok = r#"[[syntax_rules]]
id = "depth4"
language = "html"
activation = [{ kind = "any", conditions = [{ kind = "any", conditions = [{ kind = "any", conditions = [{ kind = "any", conditions = [{ kind = "file_extension", extension = "j2" }] }] }] }] }]
operation = { kind = "template_symbols", requires_loader = false, tags = ["a"], filters = [], libraries = [], library_routes = {} }
"#;
    assert!(
        FrameworkHarness::from_manifests(&[(".acdd/frameworks/depth4.toml", max_depth_ok)]).is_ok()
    );

    #[cfg(feature = "lang-html")]
    {
        let deferred_registry =
            FrameworkHarness::from_manifests(&[(".acdd/frameworks/custom.toml", syntax_pack)])
                .unwrap()
                .registry;
        let ctx = deferred_registry.language_context_for_path("templates/page.html");
        assert!(ctx.has_syntax_gated_rules());
        assert_eq!(
            ctx.syntax_activation_keys().exact_attributes,
            BTreeSet::from(["x-data".to_owned()])
        );
        assert_eq!(
            ctx.syntax_activation_keys().attribute_prefixes,
            BTreeSet::from(["x-bind:".to_owned(), "x-on:".to_owned()])
        );

        let empty_signals = FileActivationSignals::default();
        let x_data_signals = FileActivationSignals {
            syntax_attributes: BTreeSet::from(["x-data".to_owned()]),
        };
        let x_on_signals = FileActivationSignals {
            syntax_attributes: BTreeSet::from(["x-on:click".to_owned()]),
        };

        let rule = ctx
            .syntax_rules
            .iter()
            .find(|rule| rule.pack == "custom" && rule.id.as_str() == "syntax-magic")
            .expect("deferred syntax-gated rule must remain retained in LanguageContext");
        assert!(!ctx.is_syntax_rule_active(rule, "templates/page.html", &empty_signals));
        assert!(ctx.is_syntax_rule_active(rule, "templates/page.html", &x_data_signals));
        assert!(ctx.is_syntax_rule_active(rule, "templates/page.html", &x_on_signals));
        assert!(ctx.is_syntax_rule_active(rule, "templates/page.j2", &empty_signals));

        #[cfg(feature = "lang-typescript")]
        {
            let pkg_registry = FrameworkHarness::from_manifests(&[
                ("package.json", r#"{"dependencies":{"alpinejs":"^3.13"}}"#),
                (".acdd/frameworks/custom.toml", syntax_pack),
            ])
            .unwrap()
            .registry;
            let pkg_ctx = pkg_registry.language_context_for_path("app.js");
            let pkg_rule = pkg_ctx
                .syntax_rules
                .iter()
                .find(|rule| rule.pack == "custom" && rule.id.as_str() == "syntax-magic")
                .expect("package-activated rule retained in LanguageContext");
            assert!(pkg_ctx.is_syntax_rule_active(pkg_rule, "app.js", &empty_signals));
        }
    }
}

#[test]
fn convention_fields_validate_merge_replace_and_disable_matrix() {
    let valid_toml = r#"
data_carrier_decorators = ["dataclasses.dataclass"]

[[class_hierarchy_receivers]]
bases = ["django.db.models.Model"]
members = []
data_carrier = true
per_file_name = true
overrides = ["save", "clean_*"]

[[exported_entrypoints]]
name = "wsgi.application"
activation = [{ kind = "package", name = "django" }]

[[test_drivers]]
pattern = "django.test.TestCase"
"#;
    let valid_yaml = r#"
data_carrier_decorators: [attrs.define]
class_hierarchy_receivers:
  - bases: [pydantic.BaseModel]
    members: []
    data_carrier: true
    overrides: [model_*]
exported_entrypoints:
  - name: app.main
    activation:
      - kind: any
        conditions:
          - kind: package
            name: pydantic
test_drivers:
  - pattern: pytest.mark.parametrize
"#;
    for (ext, src) in [("toml", valid_toml), ("yaml", valid_yaml)] {
        let manifest = format!(".acdd/frameworks/custom.{ext}");
        let harness = FrameworkHarness::from_manifests(&[(manifest.as_str(), src)])
            .unwrap_or_else(|e| panic!("valid .{ext} convention manifest failed: {e:#}"));
        assert!(!harness
            .registry
            .language_context_for_path("app.py")
            .class_hierarchy_receivers
            .is_empty());
    }

    for (label, src) in [
        (
            "empty members and no convention fields",
            "[[class_hierarchy_receivers]]\nbases = ['foo.Bar']\nprovider = 'foo'\nmembers = []\n",
        ),
        (
            "exported_entrypoints missing activation",
            "[[exported_entrypoints]]\nname = 'wsgi.app'\nactivation = []\n",
        ),
        (
            "exported_entrypoints non-package activation",
            "[[exported_entrypoints]]\nname = 'wsgi.app'\nactivation = [{ kind = 'file_extension', extension = 'py' }]\n",
        ),
        (
            "exported_entrypoints mixed Any activation",
            "[[exported_entrypoints]]\nname = 'wsgi.app'\nactivation = [{ kind = 'any', conditions = [{ kind = 'package', name = 'django' }, { kind = 'file_extension', extension = 'py' }] }]\n",
        ),
        (
            "bare wildcard override",
            "[[class_hierarchy_receivers]]\nbases = ['foo.Bar']\noverrides = ['*']\n",
        ),
        (
            "mid-string wildcard override",
            "[[class_hierarchy_receivers]]\nbases = ['foo.Bar']\noverrides = ['a*b']\n",
        ),
        (
            "double wildcard override",
            "[[class_hierarchy_receivers]]\nbases = ['foo.Bar']\noverrides = ['clean_**']\n",
        ),
        ("unknown convention key", "unknown_convention = true\n"),
    ] {
        assert!(
            FrameworkHarness::from_manifests(&[(".acdd/frameworks/bad.toml", src)]).is_err(),
            "expected rejection for {label}"
        );
    }

    let extend_toml = r#"
data_carrier_decorators = ["custom.data"]
[[class_hierarchy_receivers]]
bases = ["example.CustomBase"]
members = []
data_carrier = true
per_file_name = true
overrides = ["run_*"]
[[exported_entrypoints]]
name = "custom.entry"
activation = [{ kind = "package", name = "django" }]
[[test_drivers]]
pattern = "custom.Test"
"#;
    let merged = FrameworkHarness::from_manifests(&[
        (
            "pyproject.toml",
            "[project]\nname = 's'\ndependencies = ['django>=5']\n",
        ),
        (".acdd/frameworks/django.toml", extend_toml),
    ])
    .unwrap();
    let (merged_proj, _) = merged
        .registry
        .framework_scope_projection("app.py", "django");
    let merged_json = merged_proj.expect("effective django manifest");
    let custom_row = merged_json["class_hierarchy_receivers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["bases"] == serde_json::json!(["example.CustomBase"]))
        .expect("custom row preserved on extend");
    assert_eq!(custom_row["data_carrier"], true);
    assert_eq!(custom_row["per_file_name"], true);
    assert_eq!(custom_row["overrides"], serde_json::json!(["run_*"]));
    assert_eq!(
        merged_json["data_carrier_decorators"],
        serde_json::json!(["custom.data"])
    );
    assert_eq!(
        merged_json["exported_entrypoints"][0]["name"],
        "custom.entry"
    );
    assert_eq!(merged_json["test_drivers"][0]["pattern"], "custom.Test");
    assert!(merged_json["class_hierarchy_receivers"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["bases"].as_array().is_some_and(|bs| bs
            .iter()
            .any(|b| b.as_str().is_some_and(|s| s.contains("django"))))));

    let replace_toml = format!("replace = true\n{extend_toml}");
    let replaced = FrameworkHarness::from_manifests(&[
        (
            "pyproject.toml",
            "[project]\nname = 's'\ndependencies = ['django>=5']\n",
        ),
        (".acdd/frameworks/django.toml", &replace_toml),
    ])
    .unwrap();
    let (replaced_proj, _) = replaced
        .registry
        .framework_scope_projection("app.py", "django");
    let replaced_json = replaced_proj.expect("replaced django manifest");
    let replaced_rows = replaced_json["class_hierarchy_receivers"]
        .as_array()
        .unwrap();
    assert_eq!(replaced_rows.len(), 1);
    assert_eq!(replaced_rows[0]["data_carrier"], true);
    assert_eq!(replaced_rows[0]["per_file_name"], true);
    assert_eq!(replaced_rows[0]["overrides"], serde_json::json!(["run_*"]));
    assert_eq!(
        replaced_json["data_carrier_decorators"],
        serde_json::json!(["custom.data"])
    );
    assert_eq!(
        replaced_json["exported_entrypoints"],
        serde_json::json!([{"name": "custom.entry", "activation": [{"kind": "package", "name": "django"}]}])
    );
    assert_eq!(
        replaced_json["test_drivers"],
        serde_json::json!([{"pattern": "custom.Test"}])
    );

    let disabled = FrameworkHarness::from_manifests(&[
        (
            "pyproject.toml",
            "[project]\nname = 's'\ndependencies = ['django>=5']\n",
        ),
        (".acdd/frameworks/django.toml", "enabled = false\n"),
    ])
    .unwrap();
    let (disabled_proj, _) = disabled
        .registry
        .framework_scope_projection("app.py", "django");
    assert!(disabled_proj.is_none());
    assert!(!disabled
        .registry
        .language_context_for_path("app.py")
        .class_hierarchy_receivers
        .iter()
        .any(|r| r.bases.iter().any(|b| b.contains("django.db.models"))));
}
