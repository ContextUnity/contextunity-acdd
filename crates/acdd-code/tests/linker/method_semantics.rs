#![cfg(all(feature = "lang-python", feature = "lang-rust"))]

use crate::common::Workspace;
use acdd_code::{ast, store::symbols};
use acdd_core::response::{QueryOptions, ResponsePolicy};
use serde_json::Value;

const RECORD_RUST: &str = r#"
struct Record;
impl Marker for Record {
    fn persist_record(&self) {}
    fn create_record() {}
}
impl Record {
    fn direct_record(&mut self) {}
    fn static_record() {}
    fn outer_record(&self) {
        fn nested_record() {}
    }
}
fn module_record(self) {}
"#;

const RECORD_PYTHON: &str = r#"
class PythonRecord:
    def persist_python(self): pass

    @staticmethod
    def create_python(value): pass

    def implicit_static_python(value): pass

    @classmethod
    def class_python(cls): pass

    def outer_python(self):
        def nested_python(): pass
        return nested_python()

def module_python(self): pass
"#;

const RECORD_TYPESCRIPT: &str = r#"
class TsRecord {
    persist_ts(): void {}
    static create_ts(): void {}
}
function module_ts(): void {}
"#;

const NULLABLE_PYTHON: &str = r#"
from typing import Optional, Union
import typing as t
import typing_extensions as te

class Service:
    def work(self): pass

class Other:
    def other(self): pass

def optional_import(optional: Optional[Service]):
    optional.work()

def union_import(unioned: Union[Service, None]):
    unioned.work()

def union_none_first(none_first: Union[None, Service]):
    none_first.work()

def module_optional(module_optional: t.Optional[Service]):
    module_optional.work()

def extensions_union(extensions_union: te.Union[Service, None]):
    extensions_union.work()

def typed_local(value):
    local_optional: Optional[Service] = value
    local_optional.work()
    local_union: Union[Service, None] = value
    local_union.work()

def multi_nonnull(multi_nonnull: Union[Service, Other]):
    multi_nonnull.work()

def multi_nonnull_with_none(multi_nonnull_with_none: Union[Service, Other, None]):
    multi_nonnull_with_none.work()

def bad_optional_arity(bad_optional_arity: Optional[Service, Other]):
    bad_optional_arity.work()

def pep604(pep604: Service | None):
    pep604.work()

def pep604_reversed(pep604_reversed: None | Service):
    pep604_reversed.work()

def pep604_str(pep604_str: 'Service | None'):
    pep604_str.work()

def pep604_multi(pep604_multi: Service | Other):
    pep604_multi.work()
"#;

const CLEAN_PEP604_PYTHON: &str = r#"
class Service:
    def work(self): pass

class Other:
    def other(self): pass

class NoneType:
    def work(self): pass

def clean_pep604(clean: Service | None):
    clean.work()

def clean_reversed(rev: None | Service):
    rev.work()

def clean_parenthesized(paren: (Service | None)):
    paren.work()

def clean_local(value):
    local: Service | None = value
    local.work()

def clean_nonetype(nt: Service | NoneType):
    nt.work()

def clean_nested_list(lst: list[Service | None]):
    lst.work()

def clean_bad_pipe(bad: 'Service | | None'):
    bad.work()

def clean_local_quoted_paren(value):
    local_qp: '(Service | None)' = value
    local_qp.work()

class CustomUnionScope:
    class Union: pass
    def custom_union(self, cu: Union[Service, None]):
        cu.work()
"#;

fn cached_snapshot(
    cell: &'static std::sync::OnceLock<crate::common::sqlite::PersistedSnapshot>,
    files: &[(&str, &str)],
) -> &'static crate::common::sqlite::PersistedSnapshot {
    cell.get_or_init(|| {
        let workspace = Workspace::new();
        for (path, content) in files {
            workspace.write(path, content);
        }
        workspace.build();
        crate::common::sqlite::PersistedSnapshot::from_connection(&workspace.open())
    })
}

fn method_workspace() -> &'static crate::common::sqlite::PersistedSnapshot {
    static SNAPSHOT: std::sync::OnceLock<crate::common::sqlite::PersistedSnapshot> =
        std::sync::OnceLock::new();
    cached_snapshot(
        &SNAPSHOT,
        &[
            ("record.rs", RECORD_RUST),
            ("record.py", RECORD_PYTHON),
            ("record.ts", RECORD_TYPESCRIPT),
            ("nullable.py", NULLABLE_PYTHON),
            ("clean_pep604.py", CLEAN_PEP604_PYTHON),
        ],
    )
}

fn stored_node(conn: &rusqlite::Connection, path: &str, name: &str) -> (String, Value) {
    let (kind, details): (String, String) = conn
        .query_row(
            "SELECT n.kind, n.details FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE p.path=?1 AND n.name=?2",
            [path, name],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    (kind, serde_json::from_str(&details).unwrap())
}

#[path = "method_semantics/payload_and_dispatch.rs"]
mod payload_and_dispatch;
#[path = "method_semantics/rust_and_value_flow.rs"]
mod rust_and_value_flow;
