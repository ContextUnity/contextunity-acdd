//! Static dependency syntax parsing, target resolution, and cycle validation (`INV-SINGLE-OWNER`).

mod resolution;
mod resolver;
mod validation;

pub use self::resolution::{
    parse_dep_syntax, resolve_dep_target, DepScope, DepTargetResolution, ParsedDepSyntax,
};
pub use self::resolver::DepValidationIssue;
pub use self::validation::validate_spec_dependencies;
