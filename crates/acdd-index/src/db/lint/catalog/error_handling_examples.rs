//! Pass/fail eval fixtures for `syntax.swallowed_error` in Rust, Python, and TypeScript.

use super::fixtures::single_fixture;
use acdd_lint::RuleExampleFixture;

pub(super) fn swallowed_error() -> [Vec<RuleExampleFixture>; 3] {
    let truncated = format!(
        "fn noop() {{}}\nfn save() -> Result<(), String> {{ Ok(()) }}\npub fn run() {{\n    {}\n    let _ = save();\n}}\n",
        "noop();".repeat(128)
    );
    [
        vec![
            single_fixture("rust_let_underscore_result", "src/lib.rs", "fn save() -> Result<(), String> { Ok(()) }\npub fn run() {\n    let _ = save();\n}\n"),
            single_fixture("rust_alias_qualified_result", "src/lib.rs", "mod errors { pub type Result<T> = std::result::Result<T, String>; }\nfn save() -> errors::Result<()> { Ok(()) }\npub fn run() {\n    let _ = save();\n}\n"),
            single_fixture("rust_let_underscore_multiline", "src/lib.rs", "fn save() -> Result<(), String> { Ok(()) }\npub fn run() {\n    let _ =\n        save();\n}\n"),
            single_fixture("rust_ok_conversion", "src/lib.rs", "fn load() -> Result<i32, String> { Ok(1) }\npub fn run() -> Option<i32> {\n    load().ok()\n}\n"),
            single_fixture("rust_ok_then_propagate", "src/lib.rs", "fn load() -> Result<i32, String> { Ok(1) }\npub fn run() -> Option<i32> {\n    let _ = load().ok()?;\n    None\n}\n"),
            single_fixture("rust_unwrap_or_default_result", "src/lib.rs", "fn count() -> Result<i32, String> { Ok(1) }\npub fn run() -> i32 {\n    count().unwrap_or_default()\n}\n"),
            single_fixture("rust_unwrap_or_else_ignored", "src/lib.rs", "fn count() -> Result<i32, String> { Ok(1) }\npub fn run() -> i32 {\n    count().unwrap_or_else(|_| 0)\n}\n"),
            single_fixture("rust_unwrap_or_else_ignored_prefixed", "src/lib.rs", "fn count() -> Result<i32, String> { Ok(1) }\npub fn run() -> i32 {\n    count().unwrap_or_else(|_error| 0)\n}\n"),
            single_fixture("rust_if_let_ok_no_else", "src/lib.rs", "fn fetch() -> Result<i32, String> { Ok(1) }\npub fn run() {\n    if let Ok(v) = fetch() { let _x = v; }\n}\n"),
            single_fixture("rust_if_let_qualified_ok", "src/lib.rs", "fn save() -> Result<(), String> { Ok(()) }\npub fn run() {\n    if let std::result::Result::Ok(_) = save() {}\n}\n"),
            single_fixture("rust_catch_all_err_arm", "src/lib.rs", "fn work(r: Result<(), String>) {\n    match r { Ok(()) => {} Err(_) => {} }\n}\n"),
            single_fixture("rust_unreasoned_explicit_discard", "src/lib.rs", "fn save() -> Result<(), String> { Ok(()) }\npub fn run() {\n    // allow-discard\n    let _ = save();\n}\n"),
            single_fixture("rust_trailing_marker_prev_stmt", "src/lib.rs", "fn save() -> Result<(), String> { Ok(()) }\npub fn run() {\n    let _x = 1; // allow-discard: unrelated\n    let _ = save();\n}\n"),
            single_fixture("python_except_pass", "app/job.py", "def run():\n    try:\n        risky()\n    except Exception:\n        pass\n"),
            single_fixture("python_except_log_only", "app/job.py", "def run():\n    try:\n        risky()\n    except Exception as e:\n        print(e)\n"),
            single_fixture("ts_empty_catch", "app/job.ts", "function run(): void {\n    try { risky(); } catch (e) {}\n}\n"),
            single_fixture("ts_log_only_catch", "app/job.ts", "function run(): void {\n    try { risky(); } catch (e) { console.error(e); }\n}\n"),
        ],
        vec![
            single_fixture("rust_option_default", "src/lib.rs", "fn maybe() -> Option<i32> { Some(1) }\npub fn run() -> i32 {\n    maybe().unwrap_or_default()\n}\n"),
            single_fixture("rust_propagate_then_option_default", "src/lib.rs", "fn load() -> Result<Option<i32>, String> { Ok(Some(1)) }\npub fn run() -> Result<i32, String> {\n    Ok(load()?.unwrap_or_else(|| 0))\n}\n"),
            single_fixture("rust_let_underscore_propagated", "src/lib.rs", "fn save() -> Result<(), String> { Ok(()) }\npub fn run() -> Result<(), String> {\n    let _ = save()?;\n    Ok(())\n}\n"),
            single_fixture("rust_unwrap_or_else_uses_err", "src/lib.rs", "fn count() -> Result<i32, String> { Ok(1) }\npub fn run() -> i32 {\n    count().unwrap_or_else(|e| panic!(\"{e}\"))\n}\n"),
            single_fixture("rust_unwrap_or_else_uses_prefixed_err", "src/lib.rs", "fn count() -> Result<i32, String> { Ok(1) }\npub fn run() -> i32 {\n    count().unwrap_or_else(|_error| _error.len() as i32)\n}\n"),
            single_fixture("rust_unrelated_enum_err_arm", "src/lib.rs", "enum Status { Ok(()), Err(usize) }\nuse Status::{Ok, Err};\nfn work(r: Status) {\n    match r { Ok(()) => {} Err(_) => {} }\n}\n"),
            single_fixture("rust_if_let_ok_with_else", "src/lib.rs", "fn fetch() -> Result<i32, String> { Ok(1) }\npub fn run() -> i32 {\n    if let Ok(v) = fetch() { v } else { 0 }\n}\n"),
            single_fixture("rust_err_arm_returns_new_error", "src/lib.rs", "fn work(r: Result<(), String>) -> Result<(), String> {\n    match r { Ok(()) => Ok(()), Err(_) => Err(\"failed\".into()) }\n}\n"),
            single_fixture("rust_err_arm_recovery_value", "src/lib.rs", "fn work(r: Result<(), String>) -> bool {\n    match r { Ok(()) => true, Err(_) => false }\n}\n"),
            single_fixture("rust_same_line_unrelated_call", "src/lib.rs", "fn save() -> Result<(), String> { Ok(()) }\npub fn run() {\n    let v = save(); let _ = 1; drop(v);\n}\n"),
            single_fixture("rust_ambiguous_same_name_line", "src/lib.rs", "fn save() -> Result<(), String> { Ok(()) }\npub fn run() {\n    let _ = save(); let _v = save();\n}\n"),
            single_fixture("rust_unrecorded_site", "src/lib.rs", "fn save() -> Result<(), String> { Ok(()) }\npub fn run() {\n    let _ = save(); let _ = (|| {})();\n}\n"),
            single_fixture("rust_truncated_sites", "src/lib.rs", &truncated),
            single_fixture("rust_cleanup_callee", "src/lib.rs", "fn remove_file() -> Result<(), String> { Ok(()) }\npub fn run() {\n    let _ = remove_file();\n}\n"),
            single_fixture("rust_reasoned_explicit_discard", "src/lib.rs", "fn save() -> Result<(), String> { Ok(()) }\npub fn run() {\n    // allow-discard: best effort metric write\n    let _ = save();\n}\n"),
            single_fixture("python_except_reraise", "app/job.py", "def run():\n    try:\n        risky()\n    except Exception:\n        raise\n"),
            single_fixture("python_except_yield_print", "app/job.py", "def run():\n    try:\n        risky()\n    except Exception as e:\n        yield print(e)\n"),
            single_fixture("ts_catch_rethrow", "app/job.ts", "function run(): void {\n    try { risky(); } catch (e) { throw e; }\n}\n"),
            single_fixture("ts_catch_return_error", "app/job.ts", "function run(): unknown {\n    try { risky(); } catch (e) { return { error: e }; }\n}\n"),
        ],
        Vec::new(),
    ]
}
