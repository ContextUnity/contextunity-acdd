//! `fail` / `pass` / `skip` examples of the heuristic rules, in Rust, Python, and TypeScript.

use crate::db::lint::catalog::fixtures::{fixture_file, multi_fixture, single_fixture};
use acdd_core::lint::RuleExampleFixture;

/// Path classifier deciding through a prefix, suffix, and substring test of `[prefix, suffix, part]`.
fn python_classifier(name: &str, [prefix, suffix, part]: [&str; 3]) -> String {
    format!("def {name}(path):\n    if path.startswith(\"{prefix}\"):\n        return 1\n    if path.endswith(\"{suffix}\"):\n        return 2\n    if \"{part}\" in path:\n        return 3\n    return 0\n")
}

fn rust_classifier(name: &str, [prefix, suffix, part]: [&str; 3]) -> String {
    format!("pub fn {name}(path: &str) -> u8 {{\n    if path.starts_with(\"{prefix}\") {{\n        1\n    }} else if path.ends_with(\"{suffix}\") {{\n        2\n    }} else if path.contains(\"{part}\") {{\n        3\n    }} else {{\n        0\n    }}\n}}\n")
}

fn typescript_classifier(name: &str, [prefix, suffix, part]: [&str; 3]) -> String {
    format!("export function {name}(path: string): number {{\n  if (path.startsWith(\"{prefix}\")) return 1;\n  if (path.endsWith(\"{suffix}\")) return 2;\n  if (path.includes(\"{part}\")) return 3;\n  return 0;\n}}\n")
}

fn pair(name: &str, files: [(&str, String); 2]) -> RuleExampleFixture {
    multi_fixture(
        name,
        files.map(|(path, code)| fixture_file(path, &code)).into(),
    )
}

const GENERATED: [&str; 3] = ["gen/", ".pb.py", "vendor"];
const ARCHIVED: [&str; 3] = ["old/", ".bak", "archive"];
const REPEATED: [&str; 3] = [".", ".", "."];

pub(in crate::db::lint) fn text_classifier() -> [Vec<RuleExampleFixture>; 3] {
    let python = python_classifier("classify", GENERATED);
    let rust = rust_classifier("classify", GENERATED);
    [
        vec![
            single_fixture("python_path_classifier", "app/classify.py", &python),
            single_fixture("rust_path_classifier", "src/classify.rs", &rust),
            single_fixture("typescript_path_classifier", "app/classify.ts", &typescript_classifier("classify", GENERATED)),
        ],
        vec![
            single_fixture("python_single_literal_test", "app/single.py", "def is_tests(path):\n    return path.startswith(\"tests/\")\n"),
            single_fixture("python_tests_against_parameters", "app/params.py", "def classify(path, a, b, c):\n    if path.startswith(a):\n        return 1\n    if path.endswith(b):\n        return 2\n    if c in path:\n        return 3\n    return 0\n"),
            single_fixture("rust_single_literal_test", "src/single.rs", "pub fn is_tests(path: &str) -> bool {\n    path.starts_with(\"tests/\")\n}\n"),
            single_fixture("typescript_interpolated_templates", "app/tpl.ts", "export function classify(path: string, k: string): number {\n  if (path.startsWith(`${k}/`)) return 1;\n  if (path.endsWith(`.${k}`)) return 2;\n  if (path.includes(`${k}`)) return 3;\n  return 0;\n}\n"),
        ],
        vec![
            single_fixture("python_test_code_ignored", "tests/test_classify.py", &python),
            single_fixture("rust_generated_file_ignored", "src/classify.pb.rs", &rust),
        ],
    ]
}

pub(in crate::db::lint) fn classifier_overlap() -> [Vec<RuleExampleFixture>; 3] {
    let python = python_classifier("classify", GENERATED);
    let rust = rust_classifier("classify", GENERATED);
    let rust_other = rust_classifier("is_generated", GENERATED);
    let inline_modules = format!("pub mod a {{\n{rust}}}\npub mod b {{\n{rust_other}}}\n");
    [
        vec![
            pair(
                "python_modules_share_literals",
                [
                    ("app/a.py", python.clone()),
                    ("lib/b.py", python_classifier("is_generated", GENERATED)),
                ],
            ),
            pair(
                "rust_files_share_literals",
                [
                    ("src/a.rs", rust.clone()),
                    ("src/lib/b.rs", rust_other.clone()),
                ],
            ),
            single_fixture(
                "rust_inline_modules_share_literals",
                "src/lib.rs",
                &inline_modules,
            ),
        ],
        vec![
            single_fixture(
                "python_same_module_pair",
                "app/both.py",
                &format!("{python}{}", python_classifier("is_generated", GENERATED)),
            ),
            pair(
                "python_disjoint_literal_sets",
                [
                    ("app/a.py", python.clone()),
                    ("lib/b.py", python_classifier("is_archived", ARCHIVED)),
                ],
            ),
            pair(
                "python_one_repeated_literal",
                [
                    ("app/a.py", python_classifier("classify", REPEATED)),
                    ("lib/b.py", python_classifier("is_dot", REPEATED)),
                ],
            ),
            pair(
                "typescript_disjoint_literal_sets",
                [
                    ("app/a.ts", typescript_classifier("classify", GENERATED)),
                    ("lib/b.ts", typescript_classifier("isArchived", ARCHIVED)),
                ],
            ),
        ],
        vec![
            pair(
                "python_test_pair_ignored",
                [
                    ("tests/test_a.py", python),
                    (
                        "tests/test_b.py",
                        python_classifier("is_generated", GENERATED),
                    ),
                ],
            ),
            pair(
                "rust_generated_pair_ignored",
                [("src/a.pb.rs", rust), ("src/b.pb.rs", rust_other)],
            ),
        ],
    ]
}

const PYTHON_ERROR_TEXT: &str = "def run(path):\n    try:\n        open(path)\n    except OSError as error:\n        if str(error).startswith(\"No such file\"):\n            return 1\n    return 0\n";
const RUST_ERROR_TEXT: &str = "pub fn run(result: Result<u8, std::io::Error>) -> u8 {\n    match result {\n        Ok(value) => value,\n        Err(error) => u8::from(error.to_string().contains(\"not found\")),\n    }\n}\n";

pub(in crate::db::lint) fn error_text_match() -> [Vec<RuleExampleFixture>; 3] {
    [
        vec![
            single_fixture("python_error_text_prefix", "app/run.py", PYTHON_ERROR_TEXT),
            single_fixture("rust_error_text_contains", "src/run.rs", RUST_ERROR_TEXT),
            single_fixture("typescript_error_message_test", "app/run.ts", "export function run(path: string): number {\n  try {\n    return path.length;\n  } catch (error) {\n    return error.message.includes(\"timeout\") ? 1 : 2;\n  }\n}\n"),
        ],
        vec![
            single_fixture("python_non_error_conversion", "app/value.py", "def run(value):\n    return 1 if str(value).startswith(\"x\") else 0\n"),
            single_fixture("python_undeclared_conversion", "app/args.py", "def run(path):\n    try:\n        open(path)\n    except OSError as error:\n        return 1 if error.args[0] == \"missing\" else 0\n"),
            single_fixture("rust_non_error_conversion", "src/value.rs", "pub fn run(result: Result<u8, u8>) -> bool {\n    match result {\n        Ok(value) => value.to_string().contains(\"7\"),\n        Err(_) => false,\n    }\n}\n"),
            single_fixture("typescript_error_code_test", "app/code.ts", "export function run(path: string): number {\n  try {\n    return path.length;\n  } catch (error) {\n    return error.code === \"ENOENT\" ? 1 : 2;\n  }\n}\n"),
        ],
        vec![
            single_fixture("python_test_code_ignored", "tests/test_run.py", PYTHON_ERROR_TEXT),
            single_fixture("rust_generated_file_ignored", "src/run.pb.rs", RUST_ERROR_TEXT),
        ],
    ]
}

const RUST_KIND: &str = "pub const KIND: &str = \"function_item\";\n";
const PYTHON_LANGUAGE: &str = "LANGUAGE = \"rust\"\n";

/// Examples run with every fixture file taken as a member of the configured zones.
pub(in crate::db::lint) fn language_hardcode() -> [Vec<RuleExampleFixture>; 3] {
    [
        vec![
            single_fixture("rust_node_kind", "src/kind.rs", RUST_KIND),
            single_fixture(
                "rust_syntax_token",
                "src/sep.rs",
                "pub const SEPARATOR: &str = \"::\";\n",
            ),
            single_fixture("python_language_id", "app/lang.py", PYTHON_LANGUAGE),
            single_fixture(
                "typescript_keyword",
                "app/keyword.ts",
                "export const KEYWORD = \"class\";\n",
            ),
        ],
        vec![
            single_fixture(
                "rust_unrelated_literal",
                "src/title.rs",
                "pub const TITLE: &str = \"quarterly report\";\n",
            ),
            single_fixture(
                "python_unrelated_literal",
                "app/title.py",
                "TITLE = \"quarterly report\"\n",
            ),
            single_fixture(
                "typescript_interpolated_template",
                "app/tpl.ts",
                "export const kind = (k: string) => `class${k}`;\n",
            ),
        ],
        vec![
            single_fixture(
                "python_test_code_ignored",
                "tests/test_lang.py",
                PYTHON_LANGUAGE,
            ),
            single_fixture("rust_generated_file_ignored", "src/kind.pb.rs", RUST_KIND),
            single_fixture(
                "python_documentation_string_ignored",
                "app/doc.py",
                "def run():\n    \"function_definition\"\n    return 1\n",
            ),
        ],
    ]
}
