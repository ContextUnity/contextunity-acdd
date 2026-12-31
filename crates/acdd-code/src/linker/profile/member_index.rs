//! Language-owned member indexes and their lookup results.

use crate::models::Node;

/// Concrete implementors of a trait, interface, or protocol, split by satisfaction kind.
#[derive(Clone, Copy, Default)]
pub(crate) struct ImplementorSet<'a> {
    pub(crate) nominal: &'a [&'a Node],
    pub(crate) structural: &'a [&'a Node],
}

/// Language-owned, borrowed index of members for one or more compiled profiles.
pub(crate) trait LanguageMemberIndex: Send + Sync {
    /// Returns every language profile ID served by this member index.
    fn language_ids(&self) -> &'static [&'static str];

    /// Reports whether this index owns local-member lookup for a receiver.
    fn handles_receiver(&self, _receiver: &Node) -> bool {
        true
    }

    /// Looks up an ordinary local receiver without changing explicit super semantics.
    fn lookup_local_member<'a>(
        &'a self,
        receiver: &Node,
        member: &str,
        associated: bool,
        caller: &Node,
    ) -> LanguageMemberResult<'a> {
        self.lookup_member(receiver, member, associated, caller)
    }

    /// Looks up a local, trait, or framework member on `receiver`.
    fn lookup_member<'a>(
        &'a self,
        _receiver: &Node,
        _member: &str,
        _associated: bool,
        _caller: &Node,
    ) -> LanguageMemberResult<'a> {
        LanguageMemberResult::Unknown
    }

    /// Looks up a property/field declaration on `receiver`.
    fn lookup_property<'a>(&'a self, _receiver: &Node, _member: &str) -> LanguageMemberResult<'a> {
        LanguageMemberResult::Unknown
    }

    /// Looks up a member on a built-in/primitive receiver category.
    fn lookup_builtin<'a>(
        &'a self,
        _receiver: &str,
        _member: &str,
        _associated: bool,
        _caller: &Node,
    ) -> LanguageMemberResult<'a> {
        LanguageMemberResult::Unknown
    }

    /// Returns indexed concrete implementors for a trait or interface declaration.
    fn implementors(&self, _base: &Node) -> Option<ImplementorSet<'_>> {
        None
    }

    /// Reports whether `candidate` is an abstract contract (e.g. Python Protocol or ABC).
    fn is_abstract_contract(&self, _candidate: &Node) -> bool {
        false
    }

    /// Reports whether `candidate` is a subscriptable generic class.
    fn is_subscriptable_generic(&self, _candidate: &Node) -> bool {
        false
    }

    /// Returns the `impl` / struct receiver node associated with `method`.
    fn receiver_for(&self, _method: &Node) -> Option<&Node> {
        None
    }

    /// Returns the `Deref::Target` node registered for `receiver`.
    fn deref_target(&self, _receiver: &Node) -> Option<&Node> {
        None
    }

    /// Reports whether `method` is an inherent method rather than a trait impl member.
    fn is_inherent_member(&self, _method: &Node) -> bool {
        false
    }

    /// Reports whether `receiver` implements `Display` / `ToString`.
    fn builtin_local_member(&self, _receiver: &Node, _member: &str, _associated: bool) -> bool {
        false
    }

    /// Returns a configured hierarchy return policy for `receiver.member`.
    fn return_policy(
        &self,
        _receiver: &Node,
        _member: &str,
    ) -> Option<(
        &str,
        &crate::languages::manifests::ClassHierarchyReceiverRule,
        &crate::languages::manifests::ReturnPolicy,
    )> {
        None
    }

    /// Returns dynamic dispatch `(trait_method, implementors)` candidates for `receiver.member`.
    fn dynamic_dispatch(&self, _receiver: &Node, _member: &str) -> Option<(&Node, Vec<&Node>)> {
        None
    }
}

/// Result of a language member-index query, independent of any profile's storage shape.
pub(crate) enum LanguageMemberResult<'a> {
    Local(&'a Node),
    Candidates(Vec<&'a Node>),
    External {
        module: &'a str,
        import_line: usize,
        provider: Option<&'a str>,
        hierarchy: Option<(
            &'a str,
            &'a crate::languages::manifests::ClassHierarchyReceiverRule,
        )>,
    },
    /// An unindexed base may declare the member; no provider is claimed.
    Open,
    Ambiguous,
    Unknown,
}

impl<'a> LanguageMemberResult<'a> {
    /// Classifies member-index hits: none is unknown, one is local, several remain candidates.
    pub(crate) fn from_hits(hits: &[&'a Node]) -> Self {
        match hits {
            [] => Self::Unknown,
            [node] => Self::Local(node),
            _ => Self::Candidates(hits.to_vec()),
        }
    }

    /// Collects local candidate declarations from this member lookup result.
    pub fn into_nodes(self) -> Vec<&'a Node> {
        match self {
            Self::Local(node) => vec![node],
            Self::Candidates(nodes) => nodes,
            _ => Vec::new(),
        }
    }
}
