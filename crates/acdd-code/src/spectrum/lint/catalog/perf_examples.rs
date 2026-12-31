//! Examples of the built-in `perf.no_io_in_loop` rule: loop-body I/O across Rust, Python, and TypeScript.

use super::fixtures::single_fixture;
use crate::lint_contract::RuleExampleFixture;

type Fixtures = [Vec<RuleExampleFixture>; 3];

#[rustfmt::skip]
pub(crate) fn no_io_in_loop() -> Fixtures {
    let row = |name: &str, path: &str, code: &str| single_fixture(name, path, code);
    [
        vec![
            row("rust_fs_read_in_loop", "src/cli/sample.rs", "pub fn bad(paths: &[&str]) {\n    for p in paths {\n        let _ = std::fs::read_to_string(p);\n    }\n}\n"),
            row("rust_two_hop_io_in_loop", "src/cli/sample.rs", "fn read_one(path: &str) -> std::io::Result<String> {\n    std::fs::read_to_string(path)\n}\nfn load(path: &str) -> String {\n    read_one(path).unwrap_or_default()\n}\npub fn bad(paths: &[&str]) {\n    for p in paths {\n        let _ = load(p);\n    }\n}\n"),
            row("rust_recursive_helper_io_in_loop", "src/cli/sample.rs", "fn walk(path: &str, depth: u32) {\n    let _ = std::fs::read(path);\n    if depth > 0 {\n        walk(path, depth - 1);\n    }\n}\npub fn bad(paths: &[&str]) {\n    for p in paths {\n        walk(p, 2);\n    }\n}\n"),
            row("python_subprocess_in_loop", "app/loader.py", "import subprocess\ndef bad(cmds):\n    out = []\n    for c in cmds:\n        out.append(subprocess.run(c))\n    return out\n"),
            row("ts_fs_read_in_loop", "app/loader.ts", "import fs from \"fs\";\nexport function bad(paths: string[]): string[] {\n    const out: string[] = [];\n    for (const p of paths) {\n        out.push(fs.readFileSync(p, \"utf8\"));\n    }\n    return out;\n}\n"),
        ],
        vec![
            row("rust_pure_helper_in_loop", "src/cli/sample.rs", "fn format_one(path: &str) -> String {\n    path.trim().to_owned()\n}\npub fn good(paths: &[&str]) -> Vec<String> {\n    let mut out = Vec::new();\n    for p in paths {\n        out.push(format_one(p));\n    }\n    out\n}\n"),
            row("rust_fs_read_before_loop", "src/cli/sample.rs", "pub fn good(path: &str) {\n    for line in std::fs::read_to_string(path).unwrap_or_default().lines() {\n        let _ = line.len();\n    }\n}\n"),
            row("rust_io_helper_outside_loop", "src/cli/sample.rs", "fn read_one(path: &str) -> std::io::Result<String> {\n    std::fs::read_to_string(path)\n}\npub fn good(path: &str) {\n    let _ = read_one(path);\n}\n"),
            row("python_subprocess_outside_loop", "app/loader.py", "import subprocess\ndef good(cmds):\n    data = subprocess.run(cmds[0])\n    return [data for _ in cmds]\n"),
            row("ts_fs_read_outside_loop", "app/loader.ts", "import fs from \"fs\";\nexport function good(paths: string[]): string[] {\n    const first = fs.readFileSync(paths[0], \"utf8\");\n    return paths.map(() => first);\n}\n"),
        ],
        Vec::new(),
    ]
}
