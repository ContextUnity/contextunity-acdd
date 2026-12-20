use super::*;
use serde_json::json;

enum ExpectedCold<'a> {
    Filesystem,
    SourceInventory(&'a DependencyRegistry),
}

const MANIFEST: &str = ".acdd/frameworks/callables.toml";
const CONFIGURATION: &str = "app.config.ts";
const PROVIDER: &str = "providers/parcel.ts";
const PROVIDER_SOURCE: &str = "export function readParcel() { return 1; }\n";
const CONFIGURED: &str = "export default declareCove({});\n";
const PACKAGE: &str = r#"{"dependencies":{"cove-runtime":"1"}}"#;

/// Persisted callable-import workspace. The same seam proves arbitrary
/// descriptor spellings, actual callable destinations and provider-only replay
/// without a factory result.
struct CallableImports {
    workspace: crate::languages::PersistedWorkspaceHarness,
    cold_references: ColdFilesystemReferenceCache,
    renamed: bool,
    policy: Value,
    policy_source: String,
    phase_failures: std::cell::RefCell<Vec<String>>,
}

impl CallableImports {
    fn rewrite(&self, text: &str) -> String {
        [
            ("cove-runtime", "shore-runtime"),
            ("declareCove", "prepareShore"),
            ("loading", "lookup"),
            ("automatic", "enabled"),
            ("discover", "scanNow"),
            ("sourceRoot", "rootOverride"),
            ("providers", "exports"),
            ("readParcel", "loadCrate"),
            ("~/", "!/"),
            ("@/", "=/"),
        ]
        .into_iter()
        .fold(text.to_owned(), |value, (from, to)| {
            if self.renamed {
                value.replace(from, to)
            } else {
                value
            }
        })
    }

    fn built(renamed: bool) -> Self {
        let policy = pack(
            vec![],
            vec![syntax(
                "callables",
                "typescript",
                json!({
                    "kind":"component_environment", "package":"cove-runtime",
                    "config_file":"app.config.ts", "config_callee":"declareCove",
                    "enabled_key":"widgets", "modules_key":"extensions",
                    "directory":"widgets", "extension":".vue", "virtual_module":"#widgets",
                    "autoimports":[], "builtins":[], "modules":{},
                    "callable_imports": {
                        "exports":[{"directory":"providers","extension":".ts"}],
                        "aliases":["~/","@/"], "options_key":"loading",
                        "enabled_key":"automatic", "scan_key":"discover",
                        "unsupported_keys":["sourceRoot","loading.paths"]
                    }
                }),
            )],
        );
        let mut fixture = Self {
            workspace: crate::languages::PersistedWorkspaceHarness::new(),
            cold_references: ColdFilesystemReferenceCache::default(),
            renamed,
            policy_source: String::new(),
            policy,
            phase_failures: Default::default(),
        };
        fixture.policy_source = fixture.rewrite(&toml::to_string(&fixture.policy).unwrap());
        fixture
            .workspace
            .write("package.json", &fixture.rewrite(PACKAGE));
        fixture
            .workspace
            .write(CONFIGURATION, &fixture.rewrite(CONFIGURED));
        fixture.workspace.write(MANIFEST, &fixture.policy_source);
        for (path, source) in [
                (
                    "client.ts",
                    "export function invoke() { return readParcel(); }\n",
                ),
                (
                    "alias.ts",
                    "import {readParcel as chosen} from '~/providers/parcel';\ntype Selected = ReturnType<typeof chosen>;\nexport function invoke() { return chosen(); }\n",
                ),
                (
                    "second-alias.ts",
                    "import {readParcel as second} from '@/providers/parcel';\nexport function invoke() { return second(); }\n",
                ),
                (
                    "relative.ts",
                    "import {readParcel as direct} from './providers/parcel';\ntype Selected = ReturnType<typeof direct>;\nexport function invoke() { return direct(); }\n",
                ),
                (
                    "local.ts",
                    "function readParcel() { return 2; }\nexport function invoke() { return readParcel(); }\n",
                ),
                (
                    "parameter.ts",
                    "export function invoke(readParcel) { return readParcel(); }\n",
                ),
                (
                    "foreign.ts",
                    "import {readParcel} from 'foreign-kit';\nexport function invoke() { return readParcel(); }\n",
                ),
                (
                    "rebound.ts",
                    "import {readParcel as chosen} from '~/providers/parcel';\nchosen = replacement;\nexport function invoke() { return chosen(); }\n",
                ),
                (
                    "member.ts",
                    "class Service { readParcel() { return 2; } invoke() { return this.readParcel(); } }\nconst owner = {readParcel() { return 3; }};\nexport function invoke() { return owner.readParcel(); }\n",
                ),
                (
                    "written.ts",
                    "let readParcel = replacement;\nexport function invoke() { readParcel = another; return readParcel(); }\n",
                ),
                ("plain/package.json", r#"{"dependencies":{}}"#),
                (
                    "plain/client.ts",
                    "export function invoke() { return readParcel(); }\n",
                ),
        ] {
            fixture.workspace.write(path, &fixture.rewrite(source));
        }
        fixture.workspace.build();
        fixture
    }

    fn assert_exact_targets(
        &self,
        conn: &Connection,
        phase: &str,
        implicit: &str,
        alias: bool,
        relative: bool,
        target: &str,
    ) {
        let renamed = self.renamed;
        for (path, line, expression, kind, expected, exact) in [
            (
                "client.ts",
                1,
                "readParcel",
                "calls",
                implicit,
                implicit == "resolved",
            ),
            (
                "alias.ts",
                2,
                "chosen",
                "references",
                if alias { "resolved" } else { "nonexact" },
                alias,
            ),
            (
                "alias.ts",
                3,
                "chosen",
                "calls",
                if alias { "resolved" } else { "nonexact" },
                alias,
            ),
            (
                "second-alias.ts",
                2,
                "second",
                "calls",
                if alias { "resolved" } else { "nonexact" },
                alias,
            ),
            (
                "relative.ts",
                2,
                "direct",
                "references",
                if relative { "resolved" } else { "nonexact" },
                relative,
            ),
            (
                "relative.ts",
                3,
                "direct",
                "calls",
                if relative { "resolved" } else { "nonexact" },
                relative,
            ),
        ] {
            let states = coverage_statuses(conn, path, line, &self.rewrite(expression));
            if expected == "nonexact" {
                assert!(
                    !states.is_empty()
                        && states
                            .iter()
                            .all(|s| matches!(s.as_str(), "unresolved" | "ambiguous")
                                || (path != "client.ts" && s == "external")),
                    "{phase} renamed={renamed}: {path}:{line} {states:?}"
                );
            } else {
                assert_eq!(
                    states,
                    [expected],
                    "{phase} renamed={renamed}: {path}:{line}"
                );
            }
            let destinations = operations::targets_on_line(conn, path, line, kind);
            let canonical = if exact {
                vec![node_id_by_kind(
                    conn,
                    &self.rewrite(PROVIDER),
                    "function",
                    &self.rewrite(target),
                )]
            } else {
                vec![]
            };
            if exact {
                assert_eq!(canonical.len(), 1, "{phase}: actual callable Node");
            }
            assert_eq!(
                destinations, canonical,
                "{phase} renamed={renamed}: {path}:{line} exact target"
            );
        }
    }

    fn assert_lexical_precedence(&self, conn: &Connection, phase: &str) {
        for path in [
            "local.ts",
            "parameter.ts",
            "foreign.ts",
            "rebound.ts",
            "member.ts",
            "written.ts",
            "plain/client.ts",
        ] {
            let count =
                provider_edge_count(conn, path, &format!("{}/%", self.rewrite("providers")));
            assert_eq!(count, 0, "{phase}: lexical/project precedence {path}");
        }
        assert_eq!(
            coverage_statuses_for_path(conn, "local.ts", &self.rewrite("readParcel")),
            ["resolved"],
            "{phase}: real local callable stays resolved"
        );
    }

    fn assert_cold_identity(&self, conn: Connection, phase: &str, expected: ExpectedCold<'_>) {
        let (reopened, cold) = match expected {
            ExpectedCold::Filesystem => operations::check_cold(
                self.cold_references
                    .observe(&self.workspace, conn, persisted_rows),
                "filesystem cold",
            ),
            ExpectedCold::SourceInventory(registry) => {
                let adapter =
                    acdd_index::scanner::load_adapter_with_lint(self.workspace.root(), None)
                        .unwrap();
                assert!(
                    adapter.linked_workspaces.is_empty(),
                    "RAM fixture inventory requires a single self.workspace"
                );
                let report =
                    acdd_index::scanner::scan_with_adapter(self.workspace.root(), &adapter)
                        .unwrap();
                let mut sources = VirtualWorkspace::default();
                for file in report.entries {
                    let source = std::fs::read_to_string(self.workspace.path(&file.path)).unwrap();
                    assert_eq!(
                        commitments::hash(source.as_bytes()),
                        file.digest,
                        "fixture changed after scanner admission: {}",
                        file.path
                    );
                    sources.write(&file.path, &source);
                }
                for dependency_manifest in report.dependency_manifests {
                    let relative = dependency_manifest
                        .strip_prefix(self.workspace.root())
                        .unwrap()
                        .to_str()
                        .unwrap();
                    sources.write(
                        relative,
                        &std::fs::read_to_string(&dependency_manifest).unwrap(),
                    );
                }
                sources.write(
                    MANIFEST,
                    &std::fs::read_to_string(self.workspace.path(MANIFEST)).unwrap(),
                );
                let cold = sources.index_with_registry(registry).unwrap();
                operations::check_cold(
                    ColdObservations::from_connections(conn, cold, persisted_rows),
                    "source inventory semantic recomputation",
                )
            }
        };
        let actual_rows = callable_rows(&reopened);
        let expected_rows = callable_rows(&cold);
        assert_eq!(
            actual_rows.coverage, expected_rows.coverage,
            "{phase}: reopened cold/delta identity: complete coverage"
        );
        assert_eq!(
            actual_rows.occurrences, expected_rows.occurrences,
            "{phase}: reopened cold/delta identity: complete edge occurrences"
        );
        assert_eq!(
            all_local_facts(&reopened),
            all_local_facts(&cold),
            "{phase}: complete persisted facts"
        );
    }

    fn verify_phase(
        &self,
        phase: &str,
        implicit: &str,
        alias: bool,
        relative: bool,
        target: &str,
        expected: ExpectedCold<'_>,
    ) {
        let conn = self.workspace.open();
        commitments::verify(&conn).unwrap();
        assert!(error_messages(&conn).is_empty(), "{phase}");
        self.assert_exact_targets(&conn, phase, implicit, alias, relative, target);
        self.assert_lexical_precedence(&conn, phase);
        self.assert_cold_identity(conn, phase, expected);
    }

    fn check(
        &self,
        phase: &str,
        implicit: &str,
        alias: bool,
        relative: bool,
        target: &str,
        expected: ExpectedCold<'_>,
    ) {
        let observation = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.verify_phase(phase, implicit, alias, relative, target, expected)
        }));
        if let Err(payload) = observation {
            let message = payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied())
                .unwrap_or("non-string panic");
            self.phase_failures
                .borrow_mut()
                .push(format!("{phase}: {message}"));
        }
    }

    fn check_filesystem(&self, phase: &str, implicit: &str, alias: bool, relative: bool) {
        self.check_filesystem_target(phase, implicit, alias, relative, "readParcel");
    }

    fn check_filesystem_target(
        &self,
        phase: &str,
        implicit: &str,
        alias: bool,
        relative: bool,
        target: &str,
    ) {
        self.check(
            phase,
            implicit,
            alias,
            relative,
            target,
            ExpectedCold::Filesystem,
        );
    }

    fn provider_transitions(&self) {
        self.check_filesystem("missing provider", "unresolved", false, false);
        self.workspace
            .write(self.rewrite(PROVIDER), &self.rewrite(PROVIDER_SOURCE));
        self.workspace.delta(&[&self.rewrite(PROVIDER)]);
        self.check_filesystem("provider-only addition", "resolved", true, true);
        for (label, source, implicit, aliases, relative, target) in [
        (
            "export renamed",
            "export function otherParcel() { return 1; }\n",
            "unresolved",
            false,
            false,
            "readParcel",
        ),
        (
            "unknown export",
            "export {readParcel} from './missing';\n",
            "unresolved",
            false,
            false,
            "readParcel",
        ),
        (
            "local exported alias",
            "function actualParcel() { return 1; }\nexport {actualParcel as readParcel};\n",
            "resolved",
            true,
            true,
            "actualParcel",
        ),
        (
            "provider-only alias retarget",
            "function alternateParcel() { return 2; }\nexport {alternateParcel as readParcel};\n",
            "resolved",
            true,
            true,
            "alternateParcel",
        ),
        (
            "restore direct export",
            PROVIDER_SOURCE,
            "resolved",
            true,
            true,
            "readParcel",
        ),
    ] {
        self.workspace.write(self.rewrite(PROVIDER), &self.rewrite(source));
        self.workspace.delta(&[&self.rewrite(PROVIDER)]);
        self.check_filesystem_target(label, implicit, aliases, relative, target);
    }
        self.workspace.write(
            self.rewrite("providers/duplicate.ts"),
            &self.rewrite(PROVIDER_SOURCE),
        );
        self.workspace
            .delta(&[&self.rewrite("providers/duplicate.ts")]);
        self.check_filesystem("distinct complete duplicate", "ambiguous", true, true);
        self.workspace.write(
            self.rewrite("providers/duplicate.ts"),
            &self.rewrite("export {readParcel} from './missing';\n"),
        );
        self.workspace
            .delta(&[&self.rewrite("providers/duplicate.ts")]);
        self.check_filesystem("known plus unknown competitor", "nonexact", true, true);
        let duplicate = self.rewrite("providers/duplicate.ts");
        self.workspace.remove(&duplicate);
        self.workspace.delta(&[&duplicate]);
        self.check_filesystem("duplicate removed", "resolved", true, true);
    }

    fn configuration_matrix(&self) {
        let configuration_registry = FrameworkHarness::from_manifests(&[
            ("package.json", &self.rewrite(PACKAGE)),
            ("plain/package.json", r#"{"dependencies":{}}"#),
            (MANIFEST, &self.policy_source),
        ])
        .unwrap();
        assert_eq!(
            configuration_registry.registry.digest(),
            DependencyRegistry::collect_with_scan_config(self.workspace.root(), None).digest(),
            "unchanged package and policy inputs compile the same immutable registry"
        );
        for (label, source, implicit, aliases) in [
            (
                "implicit disabled",
                "export default declareCove({loading:{automatic:false}});\n",
                "unresolved",
                true,
            ),
            (
                "scan disabled",
                "export default declareCove({loading:{discover:false}});\n",
                "unresolved",
                true,
            ),
            (
                "component flag independent",
                "export default declareCove({widgets:false});\n",
                "resolved",
                true,
            ),
            (
                "dynamic options",
                "export default declareCove({loading:chooseOptions()});\n",
                "unresolved",
                false,
            ),
            (
                "dynamic flag",
                "export default declareCove({loading:{automatic:enabledNow}});\n",
                "unresolved",
                false,
            ),
            (
                "duplicate flag",
                "export default declareCove({loading:{automatic:true,automatic:false}});\n",
                "unresolved",
                false,
            ),
            (
                "spread configuration",
                "export default declareCove({...settings});\n",
                "unresolved",
                false,
            ),
            (
                "unsupported scope override",
                "export default declareCove({sourceRoot:'elsewhere'});\n",
                "unresolved",
                false,
            ),
            (
                "unsupported provider override",
                "export default declareCove({loading:{paths:['elsewhere']}});\n",
                "unresolved",
                false,
            ),
            (
                "unproved callee",
                "export default otherConfiguration({});\n",
                "unresolved",
                false,
            ),
            ("config restored", CONFIGURED, "resolved", true),
        ] {
            self.workspace.write(CONFIGURATION, &self.rewrite(source));
            self.workspace.delta(&[CONFIGURATION]);
            self.check(
                label,
                implicit,
                aliases,
                true,
                "readParcel",
                ExpectedCold::SourceInventory(&configuration_registry.registry),
            );
        }
    }

    fn descriptor_package_and_rule_lifecycle(&self) {
        let mut absent_descriptor = self.policy.clone();
        absent_descriptor["syntax_rules"][0]["operation"]
            .as_object_mut()
            .unwrap()
            .remove("callable_imports");
        self.workspace.write(
            MANIFEST,
            &self.rewrite(&toml::to_string(&absent_descriptor).unwrap()),
        );
        self.workspace.delta(&[MANIFEST]);
        self.check_filesystem("descriptor absent", "unresolved", false, true);
        self.workspace.write(MANIFEST, &self.policy_source);
        self.workspace.delta(&[MANIFEST]);
        self.check_filesystem("descriptor restored", "resolved", true, true);
        self.workspace
            .write("package.json", r#"{"dependencies":{}}"#);
        self.workspace.delta(&["package.json"]);
        self.check_filesystem("package removed", "unresolved", false, true);
        self.workspace.write("package.json", &self.rewrite(PACKAGE));
        self.workspace.delta(&["package.json"]);
        self.check_filesystem("package restored", "resolved", true, true);
        self.workspace.remove(CONFIGURATION);
        self.workspace.delta(&[CONFIGURATION]);
        self.check_filesystem("config removed", "unresolved", false, true);
        self.workspace
            .write(CONFIGURATION, &self.rewrite(CONFIGURED));
        self.workspace.delta(&[CONFIGURATION]);
        self.check_filesystem("config re-added", "resolved", true, true);
        let provider_path = self.rewrite(PROVIDER);
        self.workspace.remove(&provider_path);
        self.workspace.delta(&[&provider_path]);
        self.check_filesystem("provider removed", "unresolved", false, false);
        self.workspace
            .write(self.rewrite(PROVIDER), &self.rewrite(PROVIDER_SOURCE));
        self.workspace.delta(&[&self.rewrite(PROVIDER)]);
        self.check_filesystem("provider restored", "resolved", true, true);
        self.workspace.remove(MANIFEST);
        self.workspace.delta(&[MANIFEST]);
        self.check_filesystem("rule removed", "unresolved", false, true);
        self.workspace.write(MANIFEST, &self.policy_source);
        self.workspace.delta(&[MANIFEST]);
        self.check_filesystem("rule restored", "resolved", true, true);
    }

    fn rejected_descriptors(&self) {
        let before = publication_commitments(&self.workspace.open());
        for invalid in [
            json!({"unchecked":true}),
            json!({"aliases":["~/","~/"]}),
            json!({"aliases":(0..9).map(|index|format!("scope{index}/")).collect::<Vec<_>>()}),
            json!({"exports":[{"directory":"../providers","extension":".ts"}]}),
            json!({"unsupported_keys":["one.two.three.four.five"]}),
            json!({"unsupported_keys":(0..17).map(|index|format!("key{index}")).collect::<Vec<_>>()}),
            json!({"options_key":"x".repeat(129)}),
        ] {
            let mut rejected = self.policy.clone();
            rejected["syntax_rules"][0]["operation"]["callable_imports"]
                .as_object_mut()
                .unwrap()
                .extend(invalid.as_object().unwrap().clone());
            self.workspace.write(
                MANIFEST,
                &self.rewrite(&toml::to_string(&rejected).unwrap()),
            );
            assert!(
                crate::languages::support::with_build_permit(|| {
                    acdd_index::pipeline::build_with_cache_dir(
                        self.workspace.root(),
                        &self.workspace.db(),
                        None,
                        &self.workspace.path(".acdd/extraction-cache"),
                    )
                })
                .is_err(),
                "renamed={}: strict descriptor boundary",
                self.renamed
            );
            commitments::verify(&self.workspace.open()).unwrap();
            assert_eq!(
                publication_commitments(&self.workspace.open()),
                before,
                "rejected descriptor cannot publish"
            );
        }
        self.workspace.write(MANIFEST, &self.policy_source);
    }
}

fn run_callable_imports(renamed: bool) {
    let fixture = CallableImports::built(renamed);
    fixture.provider_transitions();
    fixture.configuration_matrix();
    fixture.descriptor_package_and_rule_lifecycle();
    fixture.rejected_descriptors();
    assert!(
        fixture.phase_failures.borrow().is_empty(),
        "{}",
        fixture.phase_failures.borrow().join("\n")
    );
}

#[test]
fn callable_imports_preserve_exact_targets_across_provider_deltas_default() {
    run_callable_imports(false);
}

#[test]
fn callable_imports_preserve_exact_targets_across_provider_deltas_renamed() {
    run_callable_imports(true);
}
