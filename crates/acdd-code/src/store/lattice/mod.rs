//! Read-only [`LatticeView`] abstraction decoupling `spectrum/` from `rusqlite`.

mod memory;
mod sqlite;
pub mod view;

pub(crate) use memory::InMemoryLattice;
#[cfg(test)]
pub(crate) use sqlite::open_test_lattice_seeded;
pub use sqlite::{
    governing_invariants_on, verified_calls_covered_cte, GoverningInvariantTarget,
    OwnedSqliteLattice,
};
pub(crate) use view::RawAnalysisGapSpan;
pub use view::{AnalyzeLattice, LatticeView, LintLattice};
