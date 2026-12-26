use crate::models::{details::NodeDetailKey, Node};

/// Resolved Python abstract contract classification derived from import/base resolution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PythonContractKind {
    Protocol,
    Abc,
}

/// Classifies a Python class strictly from its direct resolved external bases and optional metaclass.
pub(crate) fn classify_contract<'a>(
    direct_external_bases: impl IntoIterator<Item = &'a str>,
    metaclass_external: Option<&str>,
) -> Option<PythonContractKind> {
    let mut is_abc = metaclass_external == Some("abc.ABCMeta");
    for key in direct_external_bases {
        if matches!(key, "typing.Protocol" | "typing_extensions.Protocol") {
            return Some(PythonContractKind::Protocol);
        }
        if key == "abc.ABC" {
            is_abc = true;
        }
    }
    is_abc.then_some(PythonContractKind::Abc)
}

/// Reports whether a Python class accepts type subscript syntax (`Cls[T]`).
pub(crate) fn is_subscriptable_generic<'a>(
    class: &Node,
    direct_external_bases: impl IntoIterator<Item = &'a str>,
) -> bool {
    if direct_external_bases.into_iter().any(|key| {
        matches!(
            key,
            "typing.Generic"
                | "typing_extensions.Generic"
                | "typing.Protocol"
                | "typing_extensions.Protocol"
        )
    }) {
        return true;
    }
    class
        .detail_entry(NodeDetailKey::BASES)
        .as_str()
        .is_some_and(|bases| bases.contains('['))
}
