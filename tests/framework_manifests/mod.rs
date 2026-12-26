mod support;
pub(crate) use support::VirtualWorkspace;
use support::*;

mod activation;
mod commonjs;
mod convention_corpus;
mod cross_pack_relations;
mod dead_tails_seams;
mod dependencies;
mod dependency_discovery;
mod fastapi;
mod finite_operations;
mod manifest_coordinates;
mod manifest_deltas;

mod components;
