//! Contract matrix for declarative `ValuePositionSyntax` extraction and zero-noise linking.

use super::harness::PersistedWorkspaceHarness;
use crate::common::Workspace;
use std::collections::BTreeSet;

fn edge_set(conn: &rusqlite::Connection, path: &str) -> BTreeSet<(String, String, String)> {
    super::harness::calls_in(conn)
        .into_iter()
        .filter(|e| {
            e.caller_path == path && matches!(e.kind.as_str(), "references" | "possible_calls")
        })
        .map(|e| (e.caller_name, e.target_name, e.kind))
        .collect()
}

fn unresolved_expressions(conn: &rusqlite::Connection, path: &str) -> Vec<String> {
    super::harness::coverage_in(conn)
        .into_iter()
        .filter(|row| row.path == path && row.status == "unresolved")
        .map(|row| row.expression)
        .collect()
}

fn expected_set(items: &[(&str, &str, &str)]) -> BTreeSet<(String, String, String)> {
    items
        .iter()
        .map(|(s, d, k)| ((*s).to_owned(), (*d).to_owned(), (*k).to_owned()))
        .collect()
}

#[cfg(feature = "lang-typescript")]
#[test]
fn ts_js_value_position_matrix_and_zero_noise() {
    let body = "\
function fShorthand() {}\n\
function fAlias() {}\n\
function fFreeze() {}\n\
function fNested() {}\n\
function fSpread() {}\n\
function fMap() {}\n\
function fSet() {}\n\
function fKeyVal() {}\n\
function fTernA() {}\n\
function fTernB() {}\n\
function fRetObj() {}\n\
function fField() {}\n\
function fWin() {}\n\
function fDefault() {}\n\
function fCallArg() {}\n\
function fWrapParen() {}\n\
function fWrapAs() {}\n\
function fKeyOnly() {}\n\
function fShadow() {}\n\
function dispatch(cb) { return cb; }\n\
const inner = { fSpread };\n\
export const alias = fAlias;\n\
export const table = Object.freeze({ fFreeze, nested: { list: [fNested] }, ...inner });\n\
export const maps = new Map([['k', fMap]]);\n\
export const sets = new Set([fSet]);\n\
export const keyOnly = { fKeyOnly: 'label', other: fKeyVal };\n\
export function factory(cond, opt) {\n\
  return cond ? fTernA : (opt ?? fTernB);\n\
}\n\
export function retObj() { return { fRetObj }; }\n\
export function wrapParen(k) { return ({ a: fWrapParen })[k](); }\n\
export function wrapAs() { ([fWrapAs] as const).forEach(dispatch); }\n\
export function passArg() { return dispatch(fCallArg); }\n\
export class Holder { handler = fField; }\n\
export function shadowed(fShadow) { return { fShadow }; }\n\
export function plainData(x, y) { const z = x; return { z, y }; }\n\
window.Foo = { fWin };\n\
export default { fDefault };\n";

    let js_body = body.replace("([fWrapAs] as const)", "([fWrapAs])");
    for ext in ["ts", "tsx", "js", "mjs", "jsx"] {
        let ws = Workspace::new();
        let path = format!("src/sample.{ext}");
        let is_ts = matches!(ext, "ts" | "tsx");
        let source = if is_ts {
            body.replace("(cb)", "(cb: () => void)")
                .replace("(cond, opt)", "(cond: boolean, opt: (() => void) | null)")
                .replace("(k)", "(k: string)")
                .replace("(fShadow)", "(fShadow: number)")
                .replace("(x, y)", "(x: number, y: string)")
        } else {
            js_body.clone()
        };
        ws.write(&path, &source);
        ws.build();
        let conn = ws.open();
        let edges = edge_set(&conn, &path);
        let expected = expected_set(&[
            (path.rsplit('/').next().unwrap(), "fSpread", "references"),
            (path.rsplit('/').next().unwrap(), "fAlias", "references"),
            (path.rsplit('/').next().unwrap(), "fFreeze", "references"),
            (path.rsplit('/').next().unwrap(), "fNested", "references"),
            (path.rsplit('/').next().unwrap(), "fMap", "references"),
            (path.rsplit('/').next().unwrap(), "fSet", "references"),
            (path.rsplit('/').next().unwrap(), "fKeyVal", "references"),
            ("factory", "fTernA", "references"),
            ("factory", "fTernB", "references"),
            ("retObj", "fRetObj", "references"),
            ("wrapParen", "fWrapParen", "references"),
            ("wrapAs", "fWrapAs", "references"),
            ("wrapAs", "dispatch", "possible_calls"),
            ("passArg", "fCallArg", "possible_calls"),
            (
                if is_ts { "Holder" } else { "handler" },
                "fField",
                "references",
            ),
            (path.rsplit('/').next().unwrap(), "fWin", "references"),
            (path.rsplit('/').next().unwrap(), "fDefault", "references"),
        ]);
        for item in &expected {
            assert!(
                edges.contains(item),
                "{ext}: missing expected edge {item:?} in {edges:#?}"
            );
        }
        assert!(
            !edges.iter().any(|(_, dst, _)| dst == "fShadow"),
            "{ext}: shadowed local emitted edge: {edges:?}"
        );
        assert!(
            !edges.iter().any(|(_, dst, _)| dst == "fKeyOnly"),
            "{ext}: member key emitted edge: {edges:?}"
        );
        let unresolved = unresolved_expressions(&conn, &path);
        assert!(
            !unresolved
                .iter()
                .any(|e| matches!(e.as_str(), "fShadow" | "fKeyOnly" | "x" | "y" | "z")),
            "{ext}: unexpected unresolved value-position rows: {unresolved:?}"
        );
    }
}

#[cfg(feature = "lang-python")]
#[test]
fn python_value_position_matrix_and_zero_noise() {
    let ws = Workspace::new();
    let path = "app/dispatch.py";
    ws.write(
        path,
        r#"def pInner(): pass
def pList(): pass
def pTuple(): pass
def pSet(): pass
def pSplat(): pass
def pFallback(): pass
def pCondA(): pass
def pCondB(): pass
def pRetA(): pass
def pRetB(): pass
def pPairA(): pass
def pPairB(): pass
def pWrap(): pass
def pCallArg(): pass
def pShadow(): pass
def pKeyOnly(): pass
def run(cb): return cb
inner = {'a': pInner}
handlers = [pSplat]
TABLE = {**inner, 'b': (pTuple,), 'c': {pSet}, 'd': [*handlers], 'e': [pList]}
PAIR = pPairA, pPairB
def pick(cond, clock):
    chosen = clock or pFallback
    local_tbl = {'k': pCondA if cond else pCondB}
    return chosen, local_tbl
def bare_ret():
    return pRetA, pRetB
def wrap_call(k):
    return ({'a': pWrap})[k]()
def pass_arg():
    return run(pCallArg)
def shadowed(pShadow):
    return {'x': pShadow}
def plain_data(a, b):
    return a or b
def key_only():
    return {pKeyOnly: 'label'}
"#,
    );
    ws.build();
    let conn = ws.open();
    let edges = edge_set(&conn, path);
    let expected = expected_set(&[
        ("inner", "pInner", "references"),
        ("handlers", "pSplat", "references"),
        ("TABLE", "pTuple", "references"),
        ("TABLE", "pSet", "references"),
        ("TABLE", "pList", "references"),
        ("PAIR", "pPairA", "references"),
        ("PAIR", "pPairB", "references"),
        ("pick", "pFallback", "references"),
        ("pick", "pCondA", "references"),
        ("pick", "pCondB", "references"),
        ("bare_ret", "pRetA", "references"),
        ("bare_ret", "pRetB", "references"),
        ("wrap_call", "pWrap", "references"),
        ("pass_arg", "pCallArg", "possible_calls"),
    ]);
    for item in &expected {
        assert!(
            edges.contains(item),
            "python: missing expected edge {item:?} in {edges:#?}"
        );
    }
    assert!(
        !edges.iter().any(|(_, dst, _)| dst == "pShadow"),
        "python shadowed local emitted edge: {edges:?}"
    );
    assert!(
        !edges.iter().any(|(_, dst, _)| dst == "pKeyOnly"),
        "python dict key emitted edge: {edges:?}"
    );
    let unresolved = unresolved_expressions(&conn, path);
    assert!(
        !unresolved.iter().any(|e| matches!(
            e.as_str(),
            "a" | "b" | "clock" | "cond" | "pShadow" | "pKeyOnly"
        )),
        "unexpected python unresolved rows: {unresolved:?}"
    );
}

#[cfg(feature = "lang-rust")]
#[test]
fn rust_value_position_matrix_and_zero_noise() {
    let ws = Workspace::new();
    let path = "src/lib.rs";
    ws.write(
        path,
        "\
pub struct Step { pub apply: fn() }\n\
fn rStruct() {}\n\
fn rArray() {}\n\
fn apply() {}\n\
fn rTupleA() {}\n\
fn rTupleB() {}\n\
fn rIfA() {}\n\
fn rIfB() {}\n\
fn rMatchA() {}\n\
fn rMatchB() {}\n\
fn rTail() {}\n\
fn rTailIfA() {}\n\
fn rTailIfB() {}\n\
fn rSemiA() {}\n\
fn rSemiB() {}\n\
fn rCallArg() {}\n\
fn rShadow() {}\n\
mod abs_mod { pub fn abs_arg() {} pub fn abs_let() {} }\n\
pub enum Kind { Unit }\n\
fn take_kind(k: Kind) { let _ = k; }\n\
pub fn pass_enum() { take_kind(Kind::Unit); }\n\
pub struct S;\n\
impl S {\n\
    fn arr_self() {}\n\
    fn arg_self() {}\n\
    fn fld_self() {}\n\
    fn arr_type_m() {}\n\
    fn fld_type_m() {}\n\
    pub fn use_self(&self) -> Step {\n\
        let _ = [Self::arr_self];\n\
        dispatch(Self::arg_self);\n\
        Step { apply: Self::fld_self }\n\
    }\n\
}\n\
pub const TYPE_ARR: &[fn()] = &[S::arr_type_m];\n\
pub const TYPE_FLD: &[Step] = &[Step { apply: S::fld_type_m }];\n\
fn take_num(n: i32) { let _ = n; }\n\
pub fn shadow_mod(abs_mod: i32) { take_num(abs_mod); let abs_mod = 1; take_num(abs_mod); }\n\
fn dispatch(cb: fn()) { let _ = cb; }\n\
pub const HOOKS: &[fn()] = &[rArray];\n\
pub const PAIR: (fn(), fn()) = (rTupleA, rTupleB);\n\
pub fn make_step() -> Step { Step { apply: rStruct } }\n\
pub fn make_shorthand() -> Step { Step { apply } }\n\
pub fn branch(c: bool) -> fn() { let f: fn() = if c { rIfA } else { rIfB }; f }\n\
pub fn match_pick(k: i32) -> fn() { match k { 1 => rMatchA, _ => rMatchB } }\n\
pub fn tail_ret() -> fn() { rTail }\n\
pub fn tail_if(c: bool) -> fn() { if c { rTailIfA } else { rTailIfB } }\n\
pub fn semi_if(c: bool) { if c { rSemiA } else { rSemiB }; }\n\
pub fn abs_paths() { dispatch(::abs_mod::abs_arg); let _f: fn() = ::abs_mod::abs_let; }\n\
pub fn pass_arg() { dispatch(rCallArg); }\n\
pub fn shadowed(rShadow: i32) -> i32 { let _ = [rShadow]; rShadow }\n\
pub fn plain_ref(var: &str) -> &str { let _ = &var; var }\n",
    );
    ws.build();
    let conn = ws.open();
    let edges = edge_set(&conn, path);
    let expected = expected_set(&[
        ("HOOKS", "rArray", "references"),
        ("PAIR", "rTupleA", "references"),
        ("PAIR", "rTupleB", "references"),
        ("make_step", "rStruct", "references"),
        ("make_shorthand", "apply", "references"),
        ("branch", "rIfA", "references"),
        ("branch", "rIfB", "references"),
        ("match_pick", "rMatchA", "references"),
        ("match_pick", "rMatchB", "references"),
        ("tail_ret", "rTail", "references"),
        ("tail_if", "rTailIfA", "references"),
        ("tail_if", "rTailIfB", "references"),
        ("abs_paths", "abs_arg", "possible_calls"),
        ("abs_paths", "abs_let", "references"),
        ("use_self", "arr_self", "references"),
        ("use_self", "arg_self", "possible_calls"),
        ("use_self", "fld_self", "references"),
        ("TYPE_ARR", "arr_type_m", "references"),
        ("TYPE_FLD", "fld_type_m", "references"),
        ("pass_enum", "Unit", "references"),
        ("pass_arg", "rCallArg", "possible_calls"),
    ]);
    for item in &expected {
        assert!(
            edges.contains(item),
            "rust: missing expected edge {item:?} in {edges:#?}"
        );
    }
    assert!(
        !edges
            .iter()
            .any(|(src, dst, _)| src == "shadow_mod" && dst == "abs_mod"),
        "shadowed submodule param/local emitted edge: {edges:?}"
    );
    assert!(
        !edges
            .iter()
            .any(|(src, dst, k)| src == "pass_enum" && dst == "Unit" && k == "possible_calls"),
        "enum variant arg must not emit possible_calls: {edges:?}"
    );
    assert!(
        !edges
            .iter()
            .any(|(_, dst, _)| dst == "rSemiA" || dst == "rSemiB"),
        "rust semicolon-terminated if statement emitted edge: {edges:?}"
    );
    assert!(
        !edges.iter().any(|(_, dst, _)| dst == "rShadow"),
        "rust shadowed local emitted edge: {edges:?}"
    );
    let unresolved = unresolved_expressions(&conn, path);
    assert!(
        !unresolved
            .iter()
            .any(|e| matches!(e.as_str(), "var" | "rShadow")),
        "unexpected rust unresolved rows: {unresolved:?}"
    );
}

#[cfg(feature = "lang-typescript")]
#[test]
fn value_position_cold_and_delta_parity() {
    let harness = PersistedWorkspaceHarness::new();
    let path = "src/table.ts";
    harness.write(
        path,
        "export function a() {}\nexport function b() {}\nexport const t = { a };\n",
    );
    harness.build();

    // Add a value-position reference.
    harness.write(
        path,
        "export function a() {}\nexport function b() {}\nexport const t = { a, b };\n",
    );
    let added = harness.delta_cold(path);
    assert_eq!(added.incremental, added.cold, "delta != cold after add");

    // Remove the value-position reference.
    harness.write(
        path,
        "export function a() {}\nexport function b() {}\nexport const t = { a };\n",
    );
    let removed = harness.delta_cold(path);
    assert_eq!(
        removed.incremental, removed.cold,
        "delta != cold after remove"
    );
}

#[cfg(any(
    feature = "lang-go",
    feature = "lang-java",
    feature = "lang-kotlin",
    feature = "lang-csharp",
    feature = "lang-php",
    feature = "lang-ruby",
    feature = "lang-c",
    feature = "lang-cpp",
))]
fn assert_value_position_case(
    lang: &str,
    path: &str,
    source: &str,
    expected: &[(&str, &str, &str)],
    forbidden_dsts: &[&str],
    forbidden_unresolved: &[&str],
) {
    let ws = Workspace::new();
    ws.write(path, source);
    ws.build();
    let conn = ws.open();
    let edges = edge_set(&conn, path);
    for item in expected_set(expected) {
        assert!(
            edges.contains(&item),
            "{lang}: missing expected edge {item:?} in {edges:#?}"
        );
    }
    for dst in forbidden_dsts {
        assert!(
            !edges.iter().any(|(_, d, _)| d == dst),
            "{lang}: forbidden target {dst} emitted edge in {edges:#?}"
        );
    }
    let unresolved = unresolved_expressions(&conn, path);
    for name in forbidden_unresolved {
        assert!(
            !unresolved.iter().any(|e| e == name),
            "{lang}: unexpected unresolved row {name} in {unresolved:?}"
        );
    }
}

#[cfg(feature = "lang-go")]
#[test]
fn go_value_position_matrix() {
    assert_value_position_case(
        "go",
        "pkg/dispatch.go",
        r#"package pkg
func fSlice() {}
func fMap() {}
func fStruct() {}
func fAssign() {}
func fArg() {}
func fShadow() {}
func Handler() {}
func dispatch(cb func()) { _ = cb }
type Step struct { Run func() }
type Server struct { Handler int }
func build(fShadow int) {
    _ = []func(){fSlice}
    _ = map[string]func(){"k": fMap}
    _ = Step{Run: fStruct}
    _ = Server{Handler: 1}
    fn := fAssign
    _ = fn
    dispatch(fArg)
    _ = []int{fShadow}
}
"#,
        &[
            ("build", "fSlice", "references"),
            ("build", "fMap", "references"),
            ("build", "fStruct", "references"),
            ("build", "fAssign", "references"),
            ("build", "fArg", "possible_calls"),
        ],
        &["fShadow", "Handler"],
        &["fShadow", "fn", "cb"],
    );
}

#[cfg(feature = "lang-java")]
#[test]
fn java_value_position_matrix() {
    assert_value_position_case(
        "java",
        "app/Dispatch.java",
        r#"class Dispatch {
    static void fArr() {}
    static void fAssign() {}
    static void fTernA() {}
    static void fTernB() {}
    static void fArg() {}
    void fInst() {}
    static void dispatch(Runnable cb) {}
    void build(boolean cond) {
        Runnable[] arr = { Dispatch::fArr };
        Runnable r = Dispatch::fAssign;
        Runnable pick = cond ? Dispatch::fTernA : Dispatch::fTernB;
        dispatch(Dispatch::fArg);
        dispatch(this::fInst);
        dispatch(Dispatch::new);
    }
}
"#,
        &[
            ("build", "fArr", "references"),
            ("build", "fAssign", "references"),
            ("build", "fTernA", "references"),
            ("build", "fTernB", "references"),
            ("build", "fArg", "possible_calls"),
            ("build", "fInst", "possible_calls"),
        ],
        &["new"],
        &["cond", "cb", "r", "pick", "arr"],
    );
}

#[cfg(feature = "lang-kotlin")]
#[test]
fn kotlin_value_position_matrix() {
    assert_value_position_case(
        "kotlin",
        "app/Dispatch.kt",
        r#"fun fAssign() {}
fun fIfA() {}
fun fIfB() {}
fun fArg() {}
fun ready(): Boolean = true
fun dispatch(cb: () -> Unit) {}
class Outer {
    class Inner {
        fun nested() {}
    }
}
class Dispatch {
    fun fRef() {}
    fun boundVal() {}
    fun boundArg() {}
    fun useThis() {
        val b = this::boundVal
        dispatch(this::boundArg)
        val bc = this::class
    }
}
fun build(cond: Boolean) {
    val fn = ::fAssign
    val pick = if (ready()) ::fIfA else ::fIfB
    dispatch(::fArg)
    val bound = Dispatch::fRef
    val nested = Outer.Inner::nested
    val cls = Dispatch::class
    val ncls = Outer.Inner::class
}
"#,
        &[
            ("build", "fAssign", "references"),
            ("build", "fIfA", "references"),
            ("build", "fIfB", "references"),
            ("build", "fArg", "possible_calls"),
            ("build", "fRef", "references"),
            ("build", "nested", "references"),
            ("useThis", "boundVal", "references"),
            ("useThis", "boundArg", "possible_calls"),
        ],
        &["class"],
        &[
            "cond", "cb", "fn", "pick", "bound", "nested", "cls", "ncls", "b", "bc",
        ],
    );
}

#[cfg(feature = "lang-csharp")]
#[test]
fn csharp_value_position_matrix() {
    assert_value_position_case(
        "csharp",
        "app/Dispatch.cs",
        r#"using System;
class Dispatch {
    static void fArr() {}
    static void fAssign() {}
    static void fTernA() {}
    static void fTernB() {}
    static void fArg() {}
    static void handler() {}
    static void run(Action cb) {}
    class In {
        Action handler = null;
    }
    static void build(bool cond) {
        Action[] arr = { fArr };
        Action a = fAssign;
        Action pick = cond ? fTernA : fTernB;
        run(cb: fArg);
    }
}
"#,
        &[
            ("build", "fArr", "references"),
            ("build", "fAssign", "references"),
            ("build", "fTernA", "references"),
            ("build", "fTernB", "references"),
            ("build", "fArg", "possible_calls"),
        ],
        &["handler"],
        &["cond", "cb", "a", "pick", "arr"],
    );
}

#[cfg(feature = "lang-php")]
#[test]
fn php_value_position_matrix() {
    assert_value_position_case(
        "php",
        "app/dispatch.php",
        r#"<?php
const Limit = 2;
function Limit() {}
function KEYF() {}
function fArr() {}
function fMap() {}
function fAssign() {}
function fTernA() {}
function fTernB() {}
function fArg() {}
function dispatch($cb) {}
function build($cond) {
    $tbl = [fArr, 'k' => fMap, KEYF => 1];
    $fn = fAssign;
    $pick = $cond ? fTernA : fTernB;
    dispatch(fArg);
}
"#,
        &[
            ("build", "fArr", "references"),
            ("build", "fMap", "references"),
            ("build", "fAssign", "references"),
            ("build", "fTernA", "references"),
            ("build", "fTernB", "references"),
            ("build", "fArg", "possible_calls"),
        ],
        &["Limit", "KEYF"],
        &["cond", "cb", "tbl", "fn", "pick"],
    );
}

#[cfg(feature = "lang-ruby")]
#[test]
fn ruby_value_position_matrix() {
    assert_value_position_case(
        "ruby",
        "app/dispatch.rb",
        r#"def fArr; end
def fHash; end
def fAssign; end
def fTernA; end
def fTernB; end
def fArg; end
def rbTarget; end
def dispatch(cb); end
def build(cond)
  tbl = [fArr, { k: fHash }]
  fn = fAssign
  pick = cond ? fTernA : fTernB
  dispatch(fArg)
  return rbTarget
end
"#,
        &[
            ("build", "fArr", "references"),
            ("build", "fHash", "references"),
            ("build", "fAssign", "references"),
            ("build", "fTernA", "references"),
            ("build", "fTernB", "references"),
            ("build", "fArg", "possible_calls"),
            ("build", "rbTarget", "references"),
        ],
        &[],
        &["cond", "cb", "tbl", "fn", "pick"],
    );
}

#[cfg(feature = "lang-c")]
#[test]
fn c_value_position_matrix() {
    assert_value_position_case(
        "c",
        "src/dispatch.c",
        r#"typedef void (*fn_t)(void);
struct Step { fn_t run; };
void fArr(void) {}
void fStruct(void) {}
void fAssign(void) {}
void fTernA(void) {}
void fTernB(void) {}
void fArg(void) {}
void dispatch(fn_t cb) { (void)cb; }
void build(int cond) {
    fn_t arr[] = { fArr };
    struct Step s = { .run = fStruct };
    fn_t fn = fAssign;
    fn_t pick = cond ? fTernA : fTernB;
    dispatch(fArg);
}
"#,
        &[
            ("build", "fArr", "references"),
            ("build", "fStruct", "references"),
            ("build", "fAssign", "references"),
            ("build", "fTernA", "references"),
            ("build", "fTernB", "references"),
            ("build", "fArg", "possible_calls"),
        ],
        &[],
        &["cond", "cb", "arr", "s", "fn", "pick"],
    );
}

#[cfg(feature = "lang-cpp")]
#[test]
fn cpp_value_position_matrix() {
    assert_value_position_case(
        "cpp",
        "src/dispatch.cpp",
        r#"using fn_t = void (*)();
void fArr() {}
void fAssign() {}
void fTernA() {}
void fTernB() {}
void fArg() {}
void fDflt() {}
void fCtor() {}
void dispatch(fn_t cb) { (void)cb; }
struct K {
    fn_t f = fDflt;
    fn_t g;
    K() : g(fCtor) {}
};
void build(bool cond) {
    fn_t arr[] = { fArr };
    fn_t fn = fAssign;
    fn_t pick = cond ? fTernA : fTernB;
    dispatch(fArg);
}
"#,
        &[
            ("K", "fDflt", "references"),
            ("K", "fCtor", "references"),
            ("build", "fArr", "references"),
            ("build", "fAssign", "references"),
            ("build", "fTernA", "references"),
            ("build", "fTernB", "references"),
            ("build", "fArg", "possible_calls"),
        ],
        &[],
        &["cond", "cb", "arr", "fn", "pick"],
    );
}
