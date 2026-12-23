//! Typed signature metadata of callable declarations.

use serde::{Deserialize, Serialize};

use super::primitives::{is_false, TypeExpr};

fn default_unknown_type() -> TypeExpr {
    TypeExpr::Unknown
}

fn is_unknown_type(ty: &TypeExpr) -> bool {
    matches!(ty, TypeExpr::Unknown)
}

/// Typed positional parameter in a [`CallableSignature`].
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CallableParameter {
    /// Parameter identifier when statically named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Annotated parameter type (`TypeExpr::Unknown` when unannotated).
    #[serde(
        default = "default_unknown_type",
        skip_serializing_if = "is_unknown_type"
    )]
    pub type_expr: TypeExpr,
    /// Typed callback argument types when this parameter accepts a higher-order callable.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub callback_params: Vec<TypeExpr>,
}

/// Language-agnostic typed signature metadata for a callable declaration.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CallableSignature {
    /// Whether the callable declares a receiver parameter (`self`, `cls`, `this`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub has_receiver: bool,
    /// Non-receiver positional parameters in declaration order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<CallableParameter>,
    /// Declared return type, when explicitly annotated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_type: Option<TypeExpr>,
}

impl CallableSignature {
    /// Returns `true` when the signature carries no receiver, parameter, or return metadata.
    pub fn is_empty(&self) -> bool {
        !self.has_receiver && self.params.is_empty() && self.return_type.is_none()
    }

    /// Returns `true` when parameter and callback arity stay within cache safety bounds.
    pub fn valid(&self) -> bool {
        self.params.len() <= 128
            && self
                .params
                .iter()
                .all(|param| param.callback_params.len() <= 32)
    }
}
