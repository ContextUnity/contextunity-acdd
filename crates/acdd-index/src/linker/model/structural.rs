//! Language-agnostic inverted-index structural subtyping matcher.

use crate::models::Node;
use hashbrown::{HashMap, HashSet};

/// Member capability required by a structural contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::linker) enum MemberRequirement {
    Callable,
    Data,
}

/// Proven member capability provided by a concrete candidate type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::linker) enum CandidateMemberKind {
    Callable,
    Data,
}

impl MemberRequirement {
    #[inline]
    pub(in crate::linker) fn satisfied_by(self, candidate: CandidateMemberKind) -> bool {
        match (self, candidate) {
            (Self::Data, CandidateMemberKind::Data | CandidateMemberKind::Callable) => true,
            (Self::Callable, CandidateMemberKind::Callable) => true,
            (Self::Callable, CandidateMemberKind::Data) => false,
        }
    }
}

/// A structural contract with its required members and already-nominal implementors.
pub(in crate::linker) struct StructuralContract<'a> {
    pub(in crate::linker) id: &'a str,
    pub(in crate::linker) required: Vec<(&'a str, MemberRequirement)>,
    pub(in crate::linker) nominal: HashSet<&'a str>,
}

/// A concrete candidate type with its locally/transitively proven member capabilities.
pub(in crate::linker) struct StructuralCandidate<'a> {
    pub(in crate::linker) node: &'a Node,
    pub(in crate::linker) members: HashMap<&'a str, CandidateMemberKind>,
}

fn rarest_posting<'a, 'b>(
    required: &[(&'a str, MemberRequirement)],
    posting: &'b HashMap<&'a str, Vec<usize>>,
) -> Option<(&'a str, MemberRequirement, &'b [usize])> {
    let mut rarest: Option<(&str, MemberRequirement, &[usize])> = None;
    for &(name, req) in required {
        let list = posting.get(name)?.as_slice();
        if rarest.is_none_or(|(_, _, prev)| list.len() < prev.len()) {
            rarest = Some((name, req, list));
        }
    }
    rarest
}

fn match_contract<'a>(
    contract: &StructuralContract<'a>,
    candidates: &[StructuralCandidate<'a>],
    posting: &HashMap<&'a str, Vec<usize>>,
) -> Vec<&'a Node> {
    let Some((rarest_name, rarest_req, rarest_list)) = rarest_posting(&contract.required, posting)
    else {
        return Vec::new();
    };
    let mut matched: Vec<&'a Node> = rarest_list
        .iter()
        .map(|&idx| &candidates[idx])
        .filter(|candidate| !contract.nominal.contains(candidate.node.id.as_str()))
        .filter(|candidate| {
            candidate
                .members
                .get(rarest_name)
                .is_some_and(|&kind| rarest_req.satisfied_by(kind))
        })
        .filter(|candidate| {
            contract.required.iter().all(|&(name, req)| {
                name == rarest_name
                    || candidate
                        .members
                        .get(name)
                        .is_some_and(|&kind| req.satisfied_by(kind))
            })
        })
        .map(|candidate| candidate.node)
        .collect();
    matched.sort_unstable_by(|a, b| a.id.cmp(&b.id));
    matched.dedup_by(|a, b| a.id == b.id);
    matched
}

/// Matches concrete candidates to structural contracts via an inverted member index.
///
/// Contracts with zero required members are skipped. Candidates already in a contract's
/// `nominal` set are excluded. Returned candidate slices are sorted deterministically by `Node.id`.
pub(in crate::linker) fn match_structural_implementors<'a>(
    contracts: &[StructuralContract<'a>],
    candidates: &[StructuralCandidate<'a>],
) -> HashMap<&'a str, Vec<&'a Node>> {
    let mut result = HashMap::new();
    if contracts.is_empty() || candidates.is_empty() {
        return result;
    }
    let mut posting: HashMap<&'a str, Vec<usize>> = HashMap::new();
    for (idx, candidate) in candidates.iter().enumerate() {
        for &name in candidate.members.keys() {
            posting.entry(name).or_default().push(idx);
        }
    }
    for contract in contracts {
        let matched = match_contract(contract, candidates, &posting);
        if !matched.is_empty() {
            result.insert(contract.id, matched);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::tags::{LanguageId, NodeKind};

    fn test_node(id: &str) -> Node {
        Node {
            native_semantic: None,
            id: id.to_owned(),
            kind: NodeKind::Class,
            name: id.to_owned(),
            qualname: id.to_owned(),
            path: "m.py".to_owned(),
            line: 1,
            end_line: 1,
            is_test: false,
            language: LanguageId::Python,
            generated: false,
            details: Default::default(),
        }
    }

    #[test]
    fn structural_matcher_compatibility_marker_and_nominal_exclusion_matrix() {
        let nodes = [
            test_node("c_both_call"),
            test_node("c_data_call"),
            test_node("c_data_only"),
            test_node("c_nominal"),
        ];
        let cand =
            |idx: usize, members: &[(&'static str, CandidateMemberKind)]| StructuralCandidate {
                node: &nodes[idx],
                members: members.iter().copied().collect(),
            };
        let candidates = [
            cand(
                0,
                &[
                    ("run", CandidateMemberKind::Callable),
                    ("code", CandidateMemberKind::Callable),
                ],
            ),
            cand(
                1,
                &[
                    ("run", CandidateMemberKind::Callable),
                    ("code", CandidateMemberKind::Data),
                ],
            ),
            cand(
                2,
                &[
                    ("run", CandidateMemberKind::Data),
                    ("code", CandidateMemberKind::Data),
                ],
            ),
            cand(
                3,
                &[
                    ("run", CandidateMemberKind::Callable),
                    ("code", CandidateMemberKind::Data),
                ],
            ),
        ];
        let contracts = [
            StructuralContract {
                id: "proto",
                required: vec![
                    ("run", MemberRequirement::Callable),
                    ("code", MemberRequirement::Data),
                ],
                nominal: HashSet::from(["c_nominal"]),
            },
            StructuralContract {
                id: "marker",
                required: vec![],
                nominal: HashSet::new(),
            },
        ];
        let matched = match_structural_implementors(&contracts, &candidates);
        let ids: Vec<&str> = matched["proto"].iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, vec!["c_both_call", "c_data_call"]);
        assert!(!matched.contains_key("marker"));
        assert!(MemberRequirement::Data.satisfied_by(CandidateMemberKind::Callable));
        assert!(MemberRequirement::Data.satisfied_by(CandidateMemberKind::Data));
        assert!(MemberRequirement::Callable.satisfied_by(CandidateMemberKind::Callable));
        assert!(!MemberRequirement::Callable.satisfied_by(CandidateMemberKind::Data));
    }
}
