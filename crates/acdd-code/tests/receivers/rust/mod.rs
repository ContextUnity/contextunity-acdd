#![cfg(feature = "lang-rust")]

use acdd_code::ast;
pub(crate) mod linker {
    pub(crate) fn link(
        all: &std::collections::BTreeMap<String, acdd_code::models::Facts>,
    ) -> acdd_code::models::Graph {
        crate::common::link_facts(all)
    }
}
use std::collections::BTreeMap;

mod builtin_receivers;
mod deref_pointers;
mod field_chains;
mod iterators;
mod module_paths;
mod trait_dispatch;
mod value_flow;
