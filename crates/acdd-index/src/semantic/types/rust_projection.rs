//! Closed Rust value projections.

use serde::{Deserialize, Serialize};

/// Closed Rust-only structural value projections.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RustProjection {
    /// A generic deserializer call.
    GenericCall,
    /// An array literal.
    Array,
    /// A tuple literal.
    Tuple,
    /// A complete branch join.
    BranchJoin,
    /// Dereference a Rust value.
    Dereference,
    /// Construct a vector from a known element.
    Vector,
    /// Wrap a value in Some.
    Some,
    /// Wrap a value in Ok.
    Ok,
    /// Apply a closure through map.
    ClosureMap,
    /// Apply a closure through and_then.
    ClosureAndThen,
    /// Apply a closure through filter_map.
    ClosureFilterMap,
    /// Apply a closure through flat_map.
    ClosureFlatMap,
    /// Select an item from a flat-mapped value.
    FlatMapItem,
    /// Apply a closure with a fallback.
    ClosureMapOr,
    /// The row supplied to a database query closure.
    ClosureRow,
    /// An entry supplied to a filter_entry closure.
    FilterEntryItem,
    /// The element yielded to a Rust iteration or closure.
    IteratorItem,
    /// The value supplied by a thread-local key.
    LocalKey,
    /// The error payload of a Result value.
    ErrorPayload,
    /// Index using a string key or an unknown index expression.
    Index,
    /// Index a sequence by element.
    ElementIndex,
    /// Index a sequence by a range.
    RangeSlice,
    /// A checked range lookup on a string or sequence.
    GetRange,
    /// Map a string trimming function over a Rust value.
    MapTrim,
    /// Map conversion to an owned string over a Rust value.
    MapString,
    /// Unwrap with a string literal fallback.
    UnwrapOrStr,
    /// Map with a string literal fallback.
    MapOrStr,
    /// Map a value's string accessor.
    MapAsStr,
    /// Map a value's unsigned integer accessor.
    MapU64,
    /// Map a value's signed integer accessor.
    MapI64,
    /// Map a value's boolean accessor.
    MapBool,
    /// Map a path or OS-string accessor to a string slice.
    MapPathStr,
    /// Map conversion to an owned path.
    MapPathBuf,
    /// Map cloning over an iterator or wrapper.
    MapCloned,
    /// Filter an iterator by successful Result payloads.
    FilterMapOk,
    /// Map a JSON array accessor.
    MapArray,
    /// Map a JSON object accessor.
    MapObject,
    /// Map a TOML table accessor.
    MapTomlTable,
    /// An and_then closure that returns its argument through unshadowed Some.
    IdentitySome,
    /// A reference expression.
    Reference {
        /// Whether the reference is mutable.
        mutable: bool,
    },
}
