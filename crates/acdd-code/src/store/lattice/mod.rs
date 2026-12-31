//! Read-only [`LatticeView`] abstraction decoupling `spectrum/` from `rusqlite`.

mod sqlite;
pub mod view;

#[cfg(test)]
pub(crate) use sqlite::open_test_lattice_seeded;
pub use sqlite::{
    governing_invariants_on, verified_calls_covered_cte, GoverningInvariantTarget,
    OwnedSqliteLattice,
};
pub use view::{AnalyzeLattice, LatticeView, LintLattice};
